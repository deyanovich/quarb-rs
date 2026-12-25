//! The scalar world.
//!
//! Navigation produces nodes; a projection turns each node into a
//! [`Value`]. Quarb is value-domain agnostic, so this is a small,
//! open set of scalar shapes an adapter can return.

use super::words::is_bool_word;
use std::fmt;

/// The value of a `q(…)` literal (spec: Quarqs): the body as parsed,
/// its canonical source, and — when the body is nothing but a
/// structure of projectors (`q(::x)`, `q(%(::Name; ::Fare))`) — that
/// structure, which is what the literal then answers: a projector is
/// the simplest quarq and keeps its own type word.
#[derive(Debug, Clone)]
pub struct Quarq {
    /// The canonical spelling, `q(+ 3)`.
    pub source: String,
    /// The commands of the body, as after a pipe.
    pub body: std::sync::Arc<Vec<crate::syntax::ast::Command>>,
    /// The projector or structured projector the body spells, when
    /// it spells one and nothing else.
    pub projector: Option<Box<Value>>,
    /// The template's expansions (design paper: the quasiquote), in
    /// the order the body's holes index them; empty for a quarq
    /// without any, and for a filled one.
    pub holes: std::sync::Arc<Vec<crate::syntax::ast::Hole>>,
    /// The construct the quarq stands for exactly, when it came
    /// from a reflected node (a node overwritten, a constructor's
    /// answer): a step, a predicate, a projection — what the body's
    /// commands only approximate (design paper: the node overwrite).
    pub form: Option<Box<crate::syntax::expand::Form>>,
    /// The topic of the pushing thread at the push (spec: Quarqs,
    /// the held quarq's appliers): what `&$.x!!` takes as `$_`. None
    /// until the quarq is pushed.
    pub at: Option<Box<Value>>,
}

/// The name of the quarq's own core field, the inverse of the `q(…)`
/// wrapping: the canonical text of what the quarq stands for (the line
/// `--expand` prints). The spelling is the spec's (draft 208) and
/// lives here alone.
pub const QUARQ_TEXT_FIELD: &str = "unq";

impl Quarq {
    /// Whether the body still holds expansions to fill.
    pub fn is_template(&self) -> bool {
        !self.holes.is_empty()
    }

    /// The inverse of the wrapping: the canonical spelling inside
    /// `q(…)`, as `--expand` prints it, which for a quarq written
    /// around an invocation is the expansion the invocation received.
    pub fn unq_text(&self) -> &str {
        self.source
            .strip_prefix("q(")
            .and_then(|s| s.strip_suffix(')'))
            .unwrap_or(&self.source)
    }

    /// The quarq's own core field (spec: Quarqs; Core Fields), named
    /// by `QUARQ_TEXT_FIELD`: the engine's fact about the value, its
    /// canonical text — the line `--expand` prints. None for any other
    /// key: the thread's position answers the node's core fields as
    /// for any value.
    pub fn core_field(&self, key: &str) -> Option<Value> {
        if key == QUARQ_TEXT_FIELD {
            Some(Value::Str(self.unq_text().to_string()))
        } else {
            None
        }
    }

    /// The construct the quarq grafts as: its exact form, else its
    /// commands as a pipeline.
    pub fn into_form(self) -> crate::syntax::expand::Form {
        match self.form {
            Some(f) => *f,
            None => crate::syntax::expand::Form::Pipeline((*self.body).clone()),
        }
    }
}

impl PartialEq for Quarq {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
    }
}

/// A projected scalar value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// Absent / undefined.
    Null,
    /// A boolean (e.g. `:is-leaf`).
    Bool(bool),
    /// An integer (e.g. `:::size`, `:index`).
    Int(i64),
    /// A floating-point number.
    Float(f64),
    /// A string (e.g. `:name`, file content).
    Str(String),
    /// Bytes (spec: Bytes; the user's ruling of 2026-12-03): a run
    /// of octets a substrate holds as they are, the blob cell of a
    /// database, the content of a file or of an archive's member
    /// that is no text. It has a length and no textual form: no text
    /// coercion and no numeric one, so a command that takes a text
    /// refuses it and names `decode`. Two are equal when their
    /// octets are, they are not ordered, the empty one is falsy.
    /// It prints as a placeholder naming its length, `[bin 16_B]`,
    /// and the interchange serializations write it as base64.
    /// Shared behind an `Arc`, so a value is two words here and a
    /// copy is a pointer's.
    Bytes(std::sync::Arc<[u8]>),
    /// A list of values (produced by aggregating pipeline commands).
    /// Shared behind an `Arc`: a register read or a group's topic
    /// copies a pointer, not the elements, so a large list used as a
    /// set operand costs its construction once.
    List(std::sync::Arc<Vec<Value>>),
    /// A record: insertion-ordered fields (spec: Record). Field
    /// order is significant, matching kaiv namespaces and JSON key
    /// order. The keys are scalars, text as a rule (draft 166): the
    /// [`Record`] holds every key's text, the typed keys beside it
    /// where any is no text, and the fields' declarations.
    Record(Record),
    /// A table (spec: The Table Kind): rows of one width, with a
    /// header naming the columns (a frame) or without one (an
    /// array). The reading a list of same-shaped records admits,
    /// written `#(...)`; a hole is `null`. Shared behind an `Arc`
    /// like a list.
    Table(std::sync::Arc<Table>),
    /// A point on the UTC timeline (spec: The Temporal Fragment).
    /// `offset_min` preserves the source's UTC offset for display
    /// only — comparison is always on the timeline. Displays as
    /// ISO-8601; a midnight instant with no offset prints as a
    /// bare date.
    Instant {
        secs: i64,
        nanos: u32,
        offset_min: Option<i16>,
        /// The calendar the instant is read in (spec: Calendars):
        /// like the offset, kept for reading and display only.
        calendar: crate::calendar::Calendar,
    },
    /// A stretch of the UTC calendar named at a grain (spec: The
    /// Temporal Fragment): its first second and the grain. Displays
    /// as ISO-8601 at reduced precision (`1812`, `2025-10`,
    /// `1899-10-06T14:30`). Compares as an interval; a calendar
    /// offset moves it, and it takes no other part in arithmetic.
    Period {
        start: i64,
        grain: crate::period::Grain,
        /// The calendar whose month or year the period names.
        calendar: crate::calendar::Calendar,
    },
    /// A value on a dimension (spec: The Quantital Fragment):
    /// the magnitude scaled to the dimension's SI-base expansion
    /// (`base`, e.g. `m`, `m^2*kg/s^3`), the written form kept
    /// for display only — exactly as instants keep their written
    /// offset. Minted by unit-aware adapters (kaiv); compared and
    /// combined on the base, so `42 km` orders above `5000 m`.
    Quantity {
        value: f64,
        base: String,
        /// The authored magnitude and unit, for display
        /// (`42 km`); absent for computed quantities, which
        /// display in the base. The unit is a fixed text, a word
        /// less than a growable one: with the flag below the
        /// variant is eight words, and a [`Value`] nine (72 bytes,
        /// held by `value_is_nine_words`). A `String` here made
        /// every value in every arbor ten.
        written: Option<(f64, Box<str>)>,
        /// Whether the query wrote it glued, `2h`, a bare word of a
        /// magnitude and a built-in unit (spec: Glued literals; the
        /// user's ruling of 2026-11-29, relayed by lang: "agreed on
        /// both"). Such a literal IS the value where it is written,
        /// and its text is as it was written: it prints `2h` and
        /// gives `2h` to whatever asks for a text, where the
        /// canonical `2_h` prints `2_h`. The two compare equal, and
        /// a computed quantity is never glued.
        glued: bool,
    },
    /// A library value (spec: Command Libraries, "A library
    /// value"): what a command library built and keeps in its own
    /// form — a frame, an array, an object — so that its next
    /// command takes it as it is, with no crossing into records and
    /// lists between two commands. The engine knows its kind for
    /// messages, its text (the object's own display), and its two
    /// exports, the row reading (`| @`) and the column reading
    /// (`| %`); anything else done with one is refused by kind.
    /// Two library values are equal only when they are the same
    /// object.
    Foreign(ForeignValue),
    /// A projector (spec: Projectors, draft 164):
    /// a ladder — 1 the core field `:`, 2 the property `::`, 3 the
    /// adapter metadata `:::` — and its key. It prints as the
    /// projection is written (`::title`, the key quoted where it is
    /// no identifier) and coerces to text as the bare key. A TYPED
    /// projector (draft 166) carries a declared type in the trait
    /// brackets, `:A<int>`: it declares the field it names and
    /// stands only where a field is declared (a header item, a
    /// record key, a structured projector's item, `map`'s body);
    /// `:A<*; float>` is how a header reports an undeclared column
    /// beside its inferred type, and declares nothing.
    Projection {
        ladder: u8,
        key: String,
        typing: Option<Typing>,
    },
    /// A quarq (spec: Quarqs, draft 166): a command as it stands
    /// after a pipe, read as Quarb and not run — the value of the
    /// `q(…)` literal, the sibling of `sh(…)`. It prints as its
    /// source, two are equal when their source is, `| type` reads
    /// `quarq`; nothing runs it but the glued colon and the commands
    /// that take a command (`map`, the keyed aggregates), where it
    /// is late bound: `$_`, the registers and the cursor inside it
    /// are read where it is applied.
    Quarq(Quarq),
    /// A node reference (spec: The Capsa, "Node references"): an
    /// engine-minted value naming one node of the arbor. It prints
    /// and exports as the node's locator, two references to one node
    /// are equal whatever the readings that minted them, and `-->`
    /// resolves it back to the node. `| type` reads `node`. The
    /// value layer knows the node only as a number: the graph mints
    /// the reference and reads it back.
    Node(NodeRef),
}

/// A node reference's payload: the node's coordinate in the run
/// and its locator, rendered when the reference was minted (the
/// value layer cannot reach an adapter). Equality and hashing are
/// by coordinate.
#[derive(Clone)]
pub struct NodeRef {
    pub id: u64,
    pub locator: std::sync::Arc<str>,
}

impl NodeRef {
    pub fn new(id: u64, locator: impl Into<std::sync::Arc<str>>) -> NodeRef {
        NodeRef {
            id,
            locator: locator.into(),
        }
    }
}

impl PartialEq for NodeRef {
    fn eq(&self, other: &NodeRef) -> bool {
        self.id == other.id
    }
}

impl Eq for NodeRef {}

impl std::hash::Hash for NodeRef {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state)
    }
}

impl std::fmt::Debug for NodeRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Node({}#{})", self.locator, self.id)
    }
}

/// Fields whose names are paths of levels (`bar:A`, `bar:B`, `baz`)
/// nested into a record by level (spec: The Table, "Levels of the
/// header"): the outer names in first-met order, each holding the
/// record of what stands under it.
fn nest_by_levels(fields: Vec<(String, Value)>) -> Value {
    nest_by_levels_from(fields, 0)
}

/// The deepest nesting a header's levels make. A name is data (a
/// CSV title): one with thousands of colons recursed a frame per
/// colon and overflowed the stack. Past the bound the rest of the
/// name, colons and all, is the innermost key.
const MAX_HEADER_LEVELS: usize = 64;

fn nest_by_levels_from(fields: Vec<(String, Value)>, depth: usize) -> Value {
    if depth + 1 >= MAX_HEADER_LEVELS || !fields.iter().any(|(k, _)| k.contains(':')) {
        return Value::record(fields);
    }
    let mut out: Vec<(String, Value)> = Vec::new();
    let mut groups: Vec<(String, Vec<(String, Value)>)> = Vec::new();
    for (k, v) in fields {
        match k.split_once(':') {
            Some((outer, inner)) => match groups.iter_mut().find(|(o, _)| *o == outer) {
                Some((_, g)) => g.push((inner.to_string(), v)),
                None => {
                    out.push((outer.to_string(), Value::Null));
                    groups.push((outer.to_string(), vec![(inner.to_string(), v)]));
                }
            },
            None => out.push((k, v)),
        }
    }
    for (o, g) in groups {
        if let Some(slot) = out
            .iter_mut()
            .find(|(k, v)| *k == o && matches!(v, Value::Null))
        {
            slot.1 = nest_by_levels_from(g, depth + 1);
        }
    }
    Value::record(out)
}

/// The columns of a header as projectors nested by level (ruling
/// 2026-11-10): a name that is a path (`bar:A`) stands under its
/// outer name, `:bar:@(:A)`, level by level, and a name alone is the
/// projector it was. A header lists its columns in their order, so
/// the columns under one outer name are gathered while they stand
/// side by side: `a:x; b; a:y` keeps two groups of `a`, and the list
/// flattened gives the names back as they stood.
pub fn nest_projectors(items: Vec<(String, Option<Typing>)>) -> Vec<Value> {
    nest_projectors_from(items, 0)
}

fn nest_projectors_from(items: Vec<(String, Option<Typing>)>, depth: usize) -> Vec<Value> {
    type Run = Option<(String, Vec<(String, Option<Typing>)>)>;
    fn close(run: &mut Run, out: &mut Vec<Value>, depth: usize) {
        if let Some((outer, below)) = run.take() {
            out.push(Value::typed_projection(
                1,
                outer,
                Some(Typing::Levels(nest_projectors_from(below, depth + 1))),
            ));
        }
    }
    let mut out: Vec<Value> = Vec::new();
    let mut run: Run = None;
    for (name, typing) in items {
        match name.split_once(':') {
            Some((outer, inner)) if depth + 1 < MAX_HEADER_LEVELS => match &mut run {
                Some((o, below)) if o == outer => below.push((inner.to_string(), typing)),
                _ => {
                    close(&mut run, &mut out, depth);
                    run = Some((outer.to_string(), vec![(inner.to_string(), typing)]));
                }
            },
            _ => {
                close(&mut run, &mut out, depth);
                out.push(Value::typed_projection(1, name, typing));
            }
        }
    }
    close(&mut run, &mut out, depth);
    out
}

/// The cells nested level by level under their labels (spec: The
/// Table, "The index"): at each level a record keyed by the distinct
/// values of that level in first-met order, the innermost level
/// holding the cell.
fn nest_levels(levels: &[Vec<Value>], cells: &[Value], depth: usize) -> Value {
    let width = levels.first().map_or(0, Vec::len);
    if depth + 1 >= width {
        return Value::Record(Record::keyed(
            levels
                .iter()
                .zip(cells)
                .map(|(l, c)| (l.get(depth).cloned().unwrap_or(Value::Null), c.clone()))
                .collect(),
        ));
    }
    // the level's values as keys are (spec: Record): one key per
    // value, in the order first met
    let mut classes = super::LabelIndex::new();
    let mut keys: Vec<Value> = Vec::new();
    let mut class_of: Vec<usize> = Vec::with_capacity(levels.len());
    for l in levels {
        let k = l.get(depth).cloned().unwrap_or(Value::Null);
        let (class, new) = classes.intern(std::slice::from_ref(&k));
        if new {
            keys.push(k);
        }
        class_of.push(class);
    }
    Value::Record(Record::keyed(
        keys.into_iter()
            .enumerate()
            .map(|(class, k)| {
                let (sub_levels, sub_cells): (Vec<Vec<Value>>, Vec<Value>) = levels
                    .iter()
                    .zip(cells)
                    .zip(&class_of)
                    .filter(|(_, c)| **c == class)
                    .map(|((l, c), _)| (l.clone(), c.clone()))
                    .unzip();
                let v = nest_levels(&sub_levels, &sub_cells, depth + 1);
                (k, v)
            })
            .collect(),
    ))
}

/// A record's fields (spec: Record, draft 166): the key's text and
/// the value per field, in order; beside them the keys as VALUES
/// where any key is no text (`%(1 = "a"; 2013-01-01 = 5)`: an
/// integer and an instant, equal as values, `1` and `"1"` two keys)
/// and the declaration per field (`%(price<float> = …)`, the field
/// then fixed to its type). A record with text keys and no
/// declaration carries nothing beside its fields, the common case.
/// It derefs to the fields, so a reader sees `Vec<(String, Value)>`
/// as ever; a text key's value is its text.
#[derive(Debug, Clone, Default)]
pub struct Record {
    fields: Vec<(String, Value)>,
    /// The keys as values, one per field, where any is no text.
    keys: Option<Vec<Value>>,
    /// The declared type per field, where any field is declared.
    declared: Option<Vec<Option<ColumnType>>>,
}

impl Record {
    /// A record of text keys.
    pub fn new(fields: Vec<(String, Value)>) -> Record {
        Record {
            fields,
            keys: None,
            declared: None,
        }
    }

    /// A record keyed by values: a text key stays text, any other
    /// scalar is held typed beside its text form.
    pub fn keyed(pairs: Vec<(Value, Value)>) -> Record {
        let typed = pairs.iter().any(|(k, _)| !matches!(k, Value::Str(_)));
        let keys = typed.then(|| pairs.iter().map(|(k, _)| k.clone()).collect());
        let fields = pairs
            .into_iter()
            .map(|(k, v)| (Record::key_text(&k), v))
            .collect();
        Record {
            fields,
            keys,
            declared: None,
        }
    }

    /// The text of a key: a text as it is, any other scalar in its
    /// display form (the text `:name` reads it by).
    pub fn key_text(k: &Value) -> String {
        match k {
            Value::Str(s) => s.clone(),
            other => other.to_string(),
        }
    }

    /// The key of field `i` as a value: the typed key, or the text.
    pub fn key(&self, i: usize) -> Value {
        match self.keys.as_ref().and_then(|k| k.get(i)) {
            Some(k) => k.clone(),
            None => Value::Str(
                self.fields
                    .get(i)
                    .map(|(k, _)| k.clone())
                    .unwrap_or_default(),
            ),
        }
    }

    /// The keys as values, in order (`| keys`).
    pub fn key_values(&self) -> Vec<Value> {
        (0..self.fields.len()).map(|i| self.key(i)).collect()
    }

    /// Whether any key is no text.
    pub fn has_typed_keys(&self) -> bool {
        self.keys.is_some()
    }

    /// The field whose key equals `k` AS A VALUE (`r[[k]]`): a text
    /// key equals its text, a typed key its value.
    pub fn find_key(&self, k: &Value) -> Option<usize> {
        // keys are equal as values (spec: Record): 1 and 1.0 are one
        // number, 1 and "1" two keys, an instant one point of the
        // timeline and a quantity one magnitude however written
        (0..self.fields.len()).find(|&i| self.key(i).same_key(k))
    }

    /// The field under the text key `k` (`:name`).
    pub fn get(&self, k: &str) -> Option<&Value> {
        self.fields.iter().find(|(f, _)| f == k).map(|(_, v)| v)
    }

    /// The declared type of field `i`, `Some` where it is declared.
    pub fn declaration(&self, i: usize) -> Option<ColumnType> {
        self.declared
            .as_ref()
            .and_then(|d| d.get(i))
            .cloned()
            .flatten()
    }

    /// Whether any field is declared.
    pub fn has_declarations(&self) -> bool {
        self.declared
            .as_ref()
            .is_some_and(|d| d.iter().any(Option::is_some))
    }

    /// Field `i`'s value replaced, its key and declaration kept.
    pub fn set_value(&mut self, i: usize, v: Value) {
        if let Some(f) = self.fields.get_mut(i) {
            f.1 = v;
        }
    }

    /// Field `i` declared `ty` (`None` undeclares it).
    pub fn declare(&mut self, i: usize, ty: Option<ColumnType>) {
        let d = self
            .declared
            .get_or_insert_with(|| vec![None; self.fields.len()]);
        d.resize(self.fields.len(), None);
        d[i] = ty;
        if d.iter().all(Option::is_none) {
            self.declared = None;
        }
    }

    /// A field appended under a text key (a `push((k, v))` through
    /// the deref says the same).
    pub fn push_field(&mut self, k: String, v: Value) {
        self.push_keyed(Value::Str(k), v, None);
    }

    /// A field appended under a key value, with its declaration.
    pub fn push_keyed(&mut self, k: Value, v: Value, ty: Option<ColumnType>) {
        let n = self.fields.len();
        if !matches!(k, Value::Str(_)) {
            let keys = self.keys.get_or_insert_with(|| vec![Value::Null; n]);
            keys.resize(n, Value::Null);
            // the text keys before it, held as text
            for (i, slot) in keys.iter_mut().enumerate() {
                if matches!(slot, Value::Null) {
                    *slot = Value::Str(self.fields[i].0.clone());
                }
            }
            keys.push(k.clone());
        } else if let Some(keys) = &mut self.keys {
            keys.resize(n, Value::Null);
            keys.push(k.clone());
        }
        if let Some(d) = &mut self.declared {
            d.resize(n, None);
            d.push(ty);
        } else if ty.is_some() {
            let mut d = vec![None; n];
            d.push(ty);
            self.declared = Some(d);
        }
        self.fields.push((Record::key_text(&k), v));
    }

    /// The value of field `i` replaced.
    pub fn set(&mut self, i: usize, v: Value) {
        if let Some(f) = self.fields.get_mut(i) {
            f.1 = v;
        }
    }

    /// The fields alone, the keys as text.
    pub fn into_fields(self) -> Vec<(String, Value)> {
        self.fields
    }

    /// The record with every value replaced by `f`'s, the keys and
    /// the declarations kept.
    pub fn map_values(self, mut f: impl FnMut(Value) -> Value) -> Record {
        Record {
            fields: self.fields.into_iter().map(|(k, v)| (k, f(v))).collect(),
            keys: self.keys,
            declared: self.declared,
        }
    }

    /// The record with its values replaced in order, each declared
    /// field casting its value into its type: a declared field "casts
    /// its value on build and keeps the type" (spec: Record), so what
    /// a command or an operator computes for it is cast or refused, as
    /// a declared column's cell is. The refusal names the field.
    pub(crate) fn with_values_cast(&self, values: Vec<Value>) -> Result<Record, String> {
        let mut cast = Vec::with_capacity(values.len());
        for (i, ((k, _), v)) in self.fields.iter().zip(values).enumerate() {
            cast.push(match self.declaration(i) {
                Some(ty) => cast_cell(&v, &ty).ok_or_else(|| {
                    format!(
                        "field '{k}' is declared {}, and the result {} does not cast to it",
                        ty.word(),
                        held_text(&v)
                    )
                })?,
                None => v,
            });
        }
        Ok(self.with_values(cast))
    }

    /// The record with its values replaced in order (`shift` keeps
    /// the keys and the declarations).
    pub fn with_values(&self, values: Vec<Value>) -> Record {
        Record {
            fields: self
                .fields
                .iter()
                .zip(values)
                .map(|((k, _), v)| (k.clone(), v))
                .collect(),
            keys: self.keys.clone(),
            declared: self.declared.clone(),
        }
    }

    /// The record of the fields at `positions`, in that order, each
    /// with its key as a value and its declaration: a slice, a
    /// choice of positions, the fields reversed. (Rebuilding from
    /// the field vector alone turned a typed key into its text.)
    pub fn pick(&self, positions: impl IntoIterator<Item = usize>) -> Record {
        let mut out = Record::default();
        for i in positions {
            if let Some((_, v)) = self.fields.get(i) {
                out.push_keyed(self.key(i), v.clone(), self.declaration(i));
            }
        }
        out
    }

    /// The record with the fields `keep(i)` admits, the keys and
    /// declarations kept in step.
    pub fn filter_fields(self, mut keep: impl FnMut(usize, &(String, Value)) -> bool) -> Record {
        let kept: Vec<bool> = self
            .fields
            .iter()
            .enumerate()
            .map(|(i, f)| keep(i, f))
            .collect();
        let pick = |v: Vec<Value>| -> Vec<Value> {
            v.into_iter()
                .zip(&kept)
                .filter(|(_, k)| **k)
                .map(|(x, _)| x)
                .collect()
        };
        Record {
            fields: self
                .fields
                .into_iter()
                .zip(&kept)
                .filter(|(_, k)| **k)
                .map(|(f, _)| f)
                .collect(),
            keys: self.keys.map(pick),
            declared: self.declared.map(|d| {
                d.into_iter()
                    .zip(&kept)
                    .filter(|(_, k)| **k)
                    .map(|(x, _)| x)
                    .collect()
            }),
        }
    }

    /// The key of field `i` in Quarb's text: a text key bare where
    /// it is an identifier, quoted otherwise; a typed key as its
    /// literal.
    pub fn key_quarb(&self, i: usize) -> String {
        match self.keys.as_ref().and_then(|k| k.get(i)) {
            Some(Value::Str(_)) | None => quarb_key(&self.fields[i].0),
            Some(k) => k.to_quarb(),
        }
    }
}

impl PartialEq for Record {
    /// Two records are equal item by item: the keys as values and
    /// the values; a declaration is no part of the value.
    fn eq(&self, other: &Record) -> bool {
        self.fields.len() == other.fields.len()
            && self
                .fields
                .iter()
                .zip(other.fields.iter())
                .enumerate()
                .all(|(i, ((_, a), (_, b)))| a == b && self.key(i) == other.key(i))
    }
}

impl std::ops::Deref for Record {
    type Target = Vec<(String, Value)>;
    fn deref(&self) -> &Vec<(String, Value)> {
        &self.fields
    }
}

impl std::ops::DerefMut for Record {
    /// Writes through to the fields; a push through here appends a
    /// text, undeclared field (the accessors read a shorter `keys`
    /// or `declared` as text and undeclared).
    fn deref_mut(&mut self) -> &mut Vec<(String, Value)> {
        &mut self.fields
    }
}

impl From<Vec<(String, Value)>> for Record {
    fn from(fields: Vec<(String, Value)>) -> Record {
        Record::new(fields)
    }
}

impl FromIterator<(String, Value)> for Record {
    fn from_iter<I: IntoIterator<Item = (String, Value)>>(iter: I) -> Record {
        Record::new(iter.into_iter().collect())
    }
}

impl IntoIterator for Record {
    type Item = (String, Value);
    type IntoIter = std::vec::IntoIter<(String, Value)>;
    fn into_iter(self) -> Self::IntoIter {
        self.fields.into_iter()
    }
}

impl<'a> IntoIterator for &'a Record {
    type Item = &'a (String, Value);
    type IntoIter = std::slice::Iter<'a, (String, Value)>;
    fn into_iter(self) -> Self::IntoIter {
        self.fields.iter()
    }
}

/// A table: rows of one width, each cell a value, `null` the hole.
/// With a header it is a frame (the columns named, `t:age` a
/// column); without one an array (`#(%(1; 2); %(3; 4))`, the ordinals
/// its columns). One kind,
/// two faces: an ndarray and a DataFrame are its two boundary forms.
#[derive(Debug, Clone)]
pub struct Table {
    pub header: Option<Vec<String>>,
    /// The cells by column, each column stored by its kind (the
    /// columnar round, 2026-11-06): a value is made on read.
    columns: Vec<Column>,
    /// How many rows the table holds (its columns are that long).
    n: usize,
    /// The declared type per column (spec: The Table, "Columns",
    /// draft 166): `Some` where a typed projector declared the
    /// column, which is then fixed to it; `None` where the column
    /// is undeclared and typed by its cells. Empty when no column
    /// is declared (the common case, every file read).
    pub declared: Vec<Option<ColumnType>>,
    /// The number of leading columns that are the INDEX (spec: The
    /// Table, "The index", draft 166): 0 on a plain table, 1 where
    /// `#(-i=:col)` named a column the labels of the rows (the
    /// column stays a column, first in the header); more under a
    /// composite index. The labels are the keys of the records the
    /// table answers (`t:A`), looked up by `t[[label]]`.
    pub index: usize,
    /// The header's name (`#(--header=…; --name=word)`, draft 166),
    /// read back by `:::name`; `column` is the no-name default on
    /// both axes, so `transpose` exchanges it with the index
    /// column's name and undoes itself.
    pub name: Option<String>,
    /// Whether the header's names are paths of levels (spec: The
    /// Table, "Levels of the header"), `bar:A` the column `A` under
    /// `bar`. The commands that make levels set it (`unstack` over
    /// several columns, the transpose of a composite index, a
    /// literal whose header names such paths) and every rebuild of
    /// the table carries it. It is false on a table read from a
    /// source or built from records: a title is one name, colons
    /// and all (ruling 2026-11-10; any colon was a level, so the
    /// title `Time (HH:MM)` nested every row under `Time (HH`).
    pub levels: bool,
}

impl PartialEq for Table {
    /// Two tables are equal cell for cell under the same header,
    /// declarations, index and name, whatever each column's storage.
    fn eq(&self, other: &Table) -> bool {
        self.header == other.header
            && self.n == other.n
            && self.width() == other.width()
            && self.declared == other.declared
            && self.index == other.index
            && self.name == other.name
            && self.header_has_levels() == other.header_has_levels()
            && (0..self.width()).all(|j| (0..self.n).all(|i| self.cell(i, j) == other.cell(i, j)))
    }
}

/// Which cells of a column are null: a bitmap, empty while none is.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Nulls {
    bits: Vec<u64>,
    len: usize,
    count: usize,
}

impl Nulls {
    fn get(&self, i: usize) -> bool {
        self.bits
            .get(i / 64)
            .is_some_and(|w| (w >> (i % 64)) & 1 == 1)
    }

    fn push(&mut self, null: bool) {
        if null {
            let w = self.len / 64;
            if self.bits.len() <= w {
                self.bits.resize(w + 1, 0);
            }
            self.bits[w] |= 1 << (self.len % 64);
            self.count += 1;
        }
        self.len += 1;
    }

    fn nulls(n: usize) -> Nulls {
        let mut out = Nulls::default();
        for _ in 0..n {
            out.push(true);
        }
        out
    }
}

/// A column's cells, stored by kind: the numbers and booleans as
/// their vectors, the texts end to end in one arena, anything else
/// (an instant, a quantity, a node reference, a list cell, or a mix
/// of kinds) as values. A column's kind is its first value's; a
/// value of another kind turns it mixed. A table reads a cell by
/// making the value, so what a reader sees is the row-form table.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Column {
    /// Nothing but nulls so far.
    Null(usize),
    Bool {
        cells: Vec<bool>,
        nulls: Nulls,
    },
    Int {
        cells: Vec<i64>,
        nulls: Nulls,
    },
    Float {
        cells: Vec<f64>,
        nulls: Nulls,
    },
    Text {
        bytes: Vec<u8>,
        ends: Vec<u32>,
        nulls: Nulls,
    },
    Mixed(Vec<Value>),
}

impl Column {
    fn len(&self) -> usize {
        match self {
            Column::Null(n) => *n,
            Column::Bool { cells, .. } => cells.len(),
            Column::Int { cells, .. } => cells.len(),
            Column::Float { cells, .. } => cells.len(),
            Column::Text { ends, .. } => ends.len(),
            Column::Mixed(cells) => cells.len(),
        }
    }

    /// Cell `i`, null past the end.
    fn get(&self, i: usize) -> Value {
        match self {
            Column::Null(_) => Value::Null,
            Column::Bool { cells, nulls } => match cells.get(i) {
                Some(b) if !nulls.get(i) => Value::Bool(*b),
                _ => Value::Null,
            },
            Column::Int { cells, nulls } => match cells.get(i) {
                Some(x) if !nulls.get(i) => Value::Int(*x),
                _ => Value::Null,
            },
            Column::Float { cells, nulls } => match cells.get(i) {
                Some(x) if !nulls.get(i) => Value::Float(*x),
                _ => Value::Null,
            },
            Column::Text { bytes, ends, nulls } => match ends.get(i) {
                Some(&end) if !nulls.get(i) => {
                    let start = if i == 0 { 0 } else { ends[i - 1] as usize };
                    Value::Str(String::from_utf8_lossy(&bytes[start..end as usize]).into_owned())
                }
                _ => Value::Null,
            },
            Column::Mixed(cells) => cells.get(i).cloned().unwrap_or(Value::Null),
        }
    }

    /// The column a first value opens, after `n` nulls.
    fn opened_by(v: &Value, n: usize) -> Column {
        let nulls = Nulls::nulls(n);
        match v {
            Value::Bool(_) => Column::Bool {
                cells: vec![false; n],
                nulls,
            },
            Value::Int(_) => Column::Int {
                cells: vec![0; n],
                nulls,
            },
            Value::Float(_) => Column::Float {
                cells: vec![0.0; n],
                nulls,
            },
            Value::Str(_) => Column::Text {
                bytes: Vec::new(),
                ends: vec![0; n],
                nulls,
            },
            _ => Column::Mixed(vec![Value::Null; n]),
        }
    }

    /// A cell appended: into the column's kind, or the column turns
    /// mixed.
    fn push(&mut self, v: Value) {
        let v = match self {
            Column::Null(n) => {
                if matches!(v, Value::Null) {
                    *n += 1;
                    return;
                }
                let n = *n;
                *self = Column::opened_by(&v, n);
                return self.push(v);
            }
            Column::Bool { cells, nulls } => match v {
                Value::Bool(b) => {
                    cells.push(b);
                    nulls.push(false);
                    return;
                }
                Value::Null => {
                    cells.push(false);
                    nulls.push(true);
                    return;
                }
                other => other,
            },
            Column::Int { cells, nulls } => match v {
                Value::Int(x) => {
                    cells.push(x);
                    nulls.push(false);
                    return;
                }
                Value::Null => {
                    cells.push(0);
                    nulls.push(true);
                    return;
                }
                other => other,
            },
            Column::Float { cells, nulls } => match v {
                Value::Float(x) => {
                    cells.push(x);
                    nulls.push(false);
                    return;
                }
                Value::Null => {
                    cells.push(0.0);
                    nulls.push(true);
                    return;
                }
                other => other,
            },
            Column::Text { bytes, ends, nulls } => match v {
                Value::Str(s) if bytes.len() + s.len() <= u32::MAX as usize => {
                    bytes.extend_from_slice(s.as_bytes());
                    ends.push(bytes.len() as u32);
                    nulls.push(false);
                    return;
                }
                Value::Null => {
                    ends.push(bytes.len() as u32);
                    nulls.push(true);
                    return;
                }
                other => other,
            },
            Column::Mixed(cells) => {
                cells.push(v);
                return;
            }
        };
        *self = Column::Mixed(self.to_values());
        self.push(v);
    }

    /// The cells at `idx`, in that order, as a column of the same
    /// kind: a gather, no value made on the way.
    fn take(&self, idx: &[usize]) -> Column {
        match self {
            Column::Null(_) => Column::Null(idx.len()),
            Column::Bool { cells, nulls } => {
                let mut taken = Nulls::default();
                let cells = idx
                    .iter()
                    .map(|&i| {
                        taken.push(nulls.get(i) || i >= cells.len());
                        cells.get(i).copied().unwrap_or(false)
                    })
                    .collect();
                Column::Bool {
                    cells,
                    nulls: taken,
                }
            }
            Column::Int { cells, nulls } => {
                let mut taken = Nulls::default();
                let cells = idx
                    .iter()
                    .map(|&i| {
                        taken.push(nulls.get(i) || i >= cells.len());
                        cells.get(i).copied().unwrap_or(0)
                    })
                    .collect();
                Column::Int {
                    cells,
                    nulls: taken,
                }
            }
            Column::Float { cells, nulls } => {
                let mut taken = Nulls::default();
                let cells = idx
                    .iter()
                    .map(|&i| {
                        taken.push(nulls.get(i) || i >= cells.len());
                        cells.get(i).copied().unwrap_or(0.0)
                    })
                    .collect();
                Column::Float {
                    cells,
                    nulls: taken,
                }
            }
            Column::Text { bytes, ends, nulls } => {
                let mut out_bytes = Vec::new();
                let mut out_ends = Vec::with_capacity(idx.len());
                let mut taken = Nulls::default();
                for &i in idx {
                    match ends.get(i) {
                        Some(&end) if !nulls.get(i) => {
                            let start = if i == 0 { 0 } else { ends[i - 1] as usize };
                            out_bytes.extend_from_slice(&bytes[start..end as usize]);
                            taken.push(false);
                        }
                        _ => taken.push(true),
                    }
                    out_ends.push(out_bytes.len() as u32);
                }
                Column::Text {
                    bytes: out_bytes,
                    ends: out_ends,
                    nulls: taken,
                }
            }
            Column::Mixed(cells) => Column::Mixed(
                idx.iter()
                    .map(|&i| cells.get(i).cloned().unwrap_or(Value::Null))
                    .collect(),
            ),
        }
    }

    fn to_values(&self) -> Vec<Value> {
        (0..self.len()).map(|i| self.get(i)).collect()
    }

    /// Cells `from..to` as a column of their own.
    fn slice(&self, from: usize, to: usize) -> Column {
        let mut out = Column::Null(0);
        for i in from..to.min(self.len()) {
            out.push(self.get(i));
        }
        out
    }

    /// Whether any cell holds what a flat table refuses (a list, a
    /// record, a table): the typed kinds never do.
    fn any_cell(&self, f: impl Fn(&Value) -> bool) -> bool {
        match self {
            Column::Mixed(cells) => cells.iter().any(f),
            _ => false,
        }
    }
}

/// The rank of text in the type order: the type every cell has.
const TEXT_RANK: usize = ColumnType::ORDER.len() - 1;

/// A column as it is built (the one-pass typed build, 2026-11-06):
/// the cells as they arrive, lossless (`raw`: the text in its arena,
/// a number as a number), and beside them the column typed as the
/// LEADER types it — the first type of the order every cell so far
/// coerces to. A cell the leader does not coerce moves the leader
/// forward: the next type of the order every cell so far coerces to
/// is found over the raw cells (text stays the last and always
/// fits), and the typed column is packed again from them — the raw
/// text is what is re-read, never a lossy parse. When the leader is
/// text and the raw column is text already the two are one, and
/// nothing is kept twice.
#[derive(Debug)]
struct ColumnBuilder {
    raw: Column,
    /// The leader's column; `None` while it is the raw column itself.
    typed: Option<Column>,
    /// The leader's rank in the order; past the end: the column
    /// stays raw (a projector cell was seen).
    leader: usize,
    /// The quantity base the leader saw first, while it is quantity.
    base: Option<String>,
    /// A declared column: every cell cast to it, or the first row
    /// that does not, held for the refusal.
    declared: Option<ColumnType>,
    failed: Option<(usize, String)>,
    /// An undeclared column in which a list of scalars arrived: a
    /// LIST column (spec: The Table, "List columns"). Its cells stay
    /// raw until the end, where the items of all of them are typed
    /// together ([`type_list_column`]).
    lists: bool,
}

impl ColumnBuilder {
    fn new(n_before: usize, declared: Option<ColumnType>) -> ColumnBuilder {
        ColumnBuilder {
            raw: Column::Null(n_before),
            typed: Some(Column::Null(n_before)),
            leader: 0,
            base: None,
            declared,
            failed: None,
            lists: false,
        }
    }

    /// A text cell: the one-pass path of a row read from its bytes.
    fn push_text(&mut self, s: &str) {
        if self.declared.is_some() || self.leader > TEXT_RANK {
            return self.push(Value::Str(s.to_string()));
        }
        if self.leader == TEXT_RANK {
            // text into a text column: nothing to coerce
            if self.typed.is_none() {
                self.raw.push(Value::Str(s.to_string()));
            } else {
                self.raw.push(Value::Str(s.to_string()));
                self.typed
                    .as_mut()
                    .expect("typed")
                    .push(Value::Str(s.to_string()));
            }
            return;
        }
        match coerce_text(s, &ColumnType::ORDER[self.leader]) {
            Some(v) if self.base_fits(&v) => {
                self.raw.push(Value::Str(s.to_string()));
                self.typed
                    .as_mut()
                    .expect("a leader below text keeps its column")
                    .push(v);
            }
            _ => {
                self.raw.push(Value::Str(s.to_string()));
                self.widen();
            }
        }
    }

    /// Any cell.
    fn push(&mut self, cell: Value) {
        if let Some(ty) = &self.declared {
            let i = self.raw.len();
            match cast_cell(&cell, ty) {
                Some(v) => self.typed.as_mut().expect("declared").push(v),
                None => {
                    if self.failed.is_none() {
                        self.failed = Some((i, held_text(&cell)));
                    }
                    self.typed.as_mut().expect("declared").push(Value::Null);
                }
            }
            self.raw.push(Value::Null);
            return;
        }
        if self.leader > TEXT_RANK {
            self.raw.push(cell);
            return;
        }
        // a column of projectors is a projector table's (held, read
        // where it is applied): its cells stay as they are
        if matches!(cell, Value::Projection { .. }) {
            self.leader = TEXT_RANK + 1;
            self.typed = None;
            self.raw.push(cell);
            return;
        }
        // a list of scalars is a list column's cell: the cells stay
        // raw, and the items are typed together when the column ends
        if crate::stdlib::list_cell(&cell) {
            self.lists = true;
            self.leader = TEXT_RANK + 1;
            self.typed = None;
            self.raw.push(cell);
            return;
        }
        if self.leader == TEXT_RANK
            && self.typed.is_none()
            && !matches!(cell, Value::Str(_) | Value::Null)
        {
            // the raw column stops being the text column: the text
            // column is made from it
            self.typed = Some(
                Self::coerced_all(&self.raw, &ColumnType::Text, &mut None)
                    .expect("every cell has a text form"),
            );
        }
        let coerced = match &cell {
            Value::Null => Some(Value::Null),
            other => coerce_cell(other, &ColumnType::ORDER[self.leader]),
        };
        match coerced {
            Some(v) if self.base_fits(&v) => {
                if let Some(t) = self.typed.as_mut() {
                    t.push(v);
                }
                self.raw.push(cell);
            }
            _ => {
                self.raw.push(cell);
                self.widen();
            }
        }
    }

    /// A quantity leader holds one dimension: the first base seen.
    fn base_fits(&mut self, v: &Value) -> bool {
        if ColumnType::ORDER[self.leader] != ColumnType::Quantity {
            return true;
        }
        match (v, &self.base) {
            (Value::Quantity { base, .. }, Some(first)) => base == first,
            (Value::Quantity { base, .. }, None) => {
                self.base = Some(base.clone());
                true
            }
            _ => true,
        }
    }

    /// The next type of the order every raw cell coerces to becomes
    /// the leader, its column packed from the raw cells.
    fn widen(&mut self) {
        // numbers beside quantities of dimension one type as numbers
        // whichever came first (ruling 2026-11-09): a percent leader
        // widens down to the float rank for them
        let dimless_mixed = (0..self.raw.len())
            .any(|i| matches!(self.raw.get(i), Value::Int(_) | Value::Float(_)))
            && (0..self.raw.len())
                .any(|i| matches!(self.raw.get(i), Value::Quantity { base, .. } if base == "1"));
        if dimless_mixed
            && let Some(rank) = ColumnType::ORDER
                .iter()
                .position(|t| *t == ColumnType::Float)
            && rank <= self.leader
        {
            let mut base = None;
            if let Some(col) = Self::coerced_all(&self.raw, &ColumnType::Float, &mut base) {
                self.leader = rank;
                self.base = None;
                self.typed = Some(col);
                return;
            }
        }
        for rank in self.leader + 1..=TEXT_RANK {
            let t = &ColumnType::ORDER[rank];
            let mut base = None;
            if let Some(col) = Self::coerced_all(&self.raw, t, &mut base) {
                self.leader = rank;
                self.base = base;
                self.typed = if rank == TEXT_RANK
                    && matches!(self.raw, Column::Text { .. } | Column::Null(_))
                {
                    None
                } else {
                    Some(col)
                };
                return;
            }
        }
        unreachable!("text is the top: every scalar has a text form")
    }

    /// Every raw cell coerced to `t` and packed, `None` where one
    /// does not coerce or the quantity bases differ.
    fn coerced_all(raw: &Column, t: &ColumnType, base: &mut Option<String>) -> Option<Column> {
        let mut out = Column::Null(0);
        // a quantity of dimension one (a percent, an angle) beside bare
        // numbers is the number it is (ruling 2026-11-09): such a
        // column types as numbers, the percent as its ratio; a column
        // of percents alone stays a quantity column
        let mixed = *t == ColumnType::Float
            && (0..raw.len()).any(|i| matches!(raw.get(i), Value::Int(_) | Value::Float(_)))
            && (0..raw.len())
                .any(|i| matches!(raw.get(i), Value::Quantity { base, .. } if base == "1"));
        for i in 0..raw.len() {
            let cell = raw.get(i);
            let v = match (&cell, mixed) {
                (Value::Quantity { value, base, .. }, true) if base == "1" => Value::Float(*value),
                _ => coerce_cell(&cell, t)?,
            };
            if *t == ColumnType::Quantity
                && let Value::Quantity { base: b, .. } = &v
            {
                match base {
                    Some(first) if first != b => return None,
                    Some(_) => {}
                    None => *base = Some(b.clone()),
                }
            }
            out.push(v);
        }
        Some(out)
    }

    fn finish(self) -> Result<Column, (usize, String)> {
        if let Some(failed) = self.failed {
            return Err(failed);
        }
        if self.lists {
            let cells: Vec<Value> = (0..self.raw.len()).map(|i| self.raw.get(i)).collect();
            let mut out = Column::Null(0);
            match type_list_column(&cells) {
                Some((_, typed)) => typed.into_iter().for_each(|c| out.push(c)),
                // lists beside single values: the checked build has
                // refused this column (`unflat_cell_refusal`), and a
                // build that cannot refuse keeps what it did before
                // there were list columns, every cell as its text
                None => {
                    return Ok(Self::coerced_all(&self.raw, &ColumnType::Text, &mut None)
                        .expect("every cell has a text form"));
                }
            }
            return Ok(out);
        }
        Ok(match self.typed {
            Some(t) => t,
            None => self.raw,
        })
    }
}

/// A list column typed (spec: The Table, "List columns"): where
/// every non-null cell of `cells` is a list of scalars and one at
/// least is there, the items' type, the least type all the items of
/// all the cells coerce to (text where no cell holds an item that
/// is not null: "a column whose lists are all empty is a list column
/// of text"), and the cells with their items coerced. `None` where a
/// cell that is not null is no such list, or no cell is a list.
pub(crate) fn type_list_column(cells: &[Value]) -> Option<(ColumnType, Vec<Value>)> {
    let mut any = false;
    let mut items: Vec<Value> = Vec::new();
    for c in cells {
        match c {
            Value::Null => {}
            Value::List(l) if l.iter().all(crate::stdlib::flat_cell) => {
                any = true;
                items.extend(l.iter().cloned());
            }
            _ => return None,
        }
    }
    if !any {
        return None;
    }
    let (ty, coerced) = if items.iter().all(|i| matches!(i, Value::Null)) {
        (ColumnType::Text, items)
    } else {
        type_column(items)
    };
    let mut next = coerced.into_iter();
    let typed = cells
        .iter()
        .map(|c| match c {
            Value::List(l) => Value::list(next.by_ref().take(l.len()).collect()),
            _ => Value::Null,
        })
        .collect();
    Some((ty, typed))
}

/// A table built a row at a time (the columnar round, 2026-11-06),
/// typed as it is built: the streamed table build's store — a
/// record per node, or a row of cells in the columns' order, pushed
/// as it is read, each column keeping its leading type as the cells
/// arrive — and every `Table::typed` call's path. No row is held in
/// row form at any point, and no second pass types the table.
#[derive(Debug)]
pub struct TableBuilder {
    header: Option<Vec<String>>,
    at: std::collections::HashMap<String, usize>,
    columns: Vec<ColumnBuilder>,
    declared: Vec<Option<ColumnType>>,
    n: usize,
}

impl Default for TableBuilder {
    fn default() -> Self {
        TableBuilder::new()
    }
}

impl TableBuilder {
    /// A builder whose header grows with the records pushed.
    pub fn new() -> TableBuilder {
        TableBuilder {
            header: Some(Vec::new()),
            at: std::collections::HashMap::new(),
            columns: Vec::new(),
            declared: Vec::new(),
            n: 0,
        }
    }

    /// A builder of a known shape: the rows pushed by ordinal under
    /// `header` (`None`: an array, as wide as its first row), the
    /// columns declared as `declared` says (empty: none).
    pub fn shaped(header: Option<Vec<String>>, declared: Vec<Option<ColumnType>>) -> TableBuilder {
        let columns = header
            .as_ref()
            .map(|h| {
                (0..h.len())
                    .map(|j| ColumnBuilder::new(0, declared.get(j).cloned().flatten()))
                    .collect()
            })
            .unwrap_or_default();
        let at = header
            .as_ref()
            .map(|h| h.iter().cloned().enumerate().map(|(j, k)| (k, j)).collect())
            .unwrap_or_default();
        TableBuilder {
            header,
            at,
            columns,
            declared,
            n: 0,
        }
    }

    pub fn n_rows(&self) -> usize {
        self.n
    }

    fn open_width(&mut self, w: usize) {
        while self.columns.len() < w {
            let j = self.columns.len();
            self.columns.push(ColumnBuilder::new(
                self.n,
                self.declared.get(j).cloned().flatten(),
            ));
        }
    }

    /// A row by ordinal: a cell past the width is dropped, a width
    /// the row lacks is null; an array's first row sets its width.
    pub fn push_row(&mut self, row: Vec<Value>) {
        if self.header.is_none() && self.n == 0 {
            self.open_width(row.len());
        }
        let w = self.columns.len();
        let mut cells = row.into_iter();
        for col in self.columns.iter_mut() {
            col.push(cells.next().unwrap_or(Value::Null));
        }
        debug_assert!(w == self.columns.len());
        self.n += 1;
    }

    /// A row of text cells by ordinal (a CSV record): an empty text
    /// is a cell the row lacks, null.
    pub fn push_text_row(&mut self, row: &[&str]) {
        if self.header.is_none() && self.n == 0 {
            self.open_width(row.len());
        }
        for (j, col) in self.columns.iter_mut().enumerate() {
            match row.get(j) {
                Some(s) if !s.is_empty() => col.push_text(s),
                _ => col.push(Value::Null),
            }
        }
        self.n += 1;
    }

    /// A record's fields as the next row: a new name opens a column
    /// (null above), a name the record lacks is null here.
    pub fn push_record(&mut self, fields: impl IntoIterator<Item = (String, Value)>) {
        let mut row: Vec<Option<Value>> = vec![None; self.columns.len()];
        for (k, v) in fields {
            let j = match self.at.get(&k) {
                Some(&j) => j,
                None => {
                    let j = self.columns.len();
                    self.at.insert(k.clone(), j);
                    self.header.get_or_insert_with(Vec::new).push(k);
                    self.columns.push(ColumnBuilder::new(self.n, None));
                    row.push(None);
                    j
                }
            };
            row[j] = Some(v);
        }
        for (j, c) in row.into_iter().enumerate() {
            self.columns[j].push(c.unwrap_or(Value::Null));
        }
        self.n += 1;
    }

    /// The table: typed as every table is, or the refusal of a
    /// declared column's cell.
    pub fn finish(self) -> Result<Table, String> {
        let header = self.header;
        let name_of = |j: usize| -> String {
            match &header {
                Some(h) => h.get(j).cloned().unwrap_or_else(|| (j + 1).to_string()),
                None => (j + 1).to_string(),
            }
        };
        let mut columns = Vec::with_capacity(self.columns.len());
        for (j, col) in self.columns.into_iter().enumerate() {
            let ty = col.declared.clone();
            match col.finish() {
                Ok(c) => columns.push(c),
                Err((i, held)) => {
                    return Err(format!(
                        "column '{}' is declared {}, and row {} holds {}, which does not cast to it",
                        name_of(j),
                        ty.map(|t| t.declared_words()).unwrap_or_default(),
                        i + 1,
                        held,
                    ));
                }
            }
        }
        let mut declared = self.declared;
        let w = columns.len();
        declared.resize(w, None);
        if declared.iter().all(Option::is_none) {
            declared.clear();
        }
        Ok(Table {
            header,
            columns,
            n: self.n,
            declared,
            index: 0,
            name: None,
            levels: false,
        })
    }
}

/// The keys a list of two or more records share in one order, when
/// every item is such a record with at least one field: the header
/// of the record array the list prints as.
fn record_array_keys(items: &[Value]) -> Option<&[(String, Value)]> {
    if items.len() < 2 {
        return None;
    }
    let Value::Record(first) = &items[0] else {
        return None;
    };
    if first.is_empty() {
        return None;
    }
    let same = items.iter().all(|v| match v {
        Value::Record(o) => {
            o.len() == first.len() && o.iter().zip(first.iter()).all(|((a, _), (b, _))| a == b)
        }
        _ => false,
    });
    same.then_some(first.as_slice())
}

/// The type of a table column (spec: The Table): one scalar type
/// per column, every non-null cell a value of it. Decided when the
/// table is built, by [`Table::new`]: the least type every non-null
/// cell coerces to, tried in this order — the lattice boolean <
/// integer < float, then the types of their own, text the top, so
/// no column fails to type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColumnType {
    Boolean,
    Integer,
    Float,
    Instant,
    Duration,
    Period,
    Quantity,
    /// A column of node references (spec: The graph as a table):
    /// the `node` column of `@| nodes`, `source` and `target` of
    /// `@| edges`. The cells stay references — node operands inside
    /// the query (`:source:.l`) — and print as the node's path.
    Node,
    /// A column of bytes values (spec: Bytes): the blob column of a
    /// database read into a table. The cells stay bytes.
    Bytes,
    Text,
    /// A TUPLE column (spec: The Table, draft 166), declared only:
    /// `key<(int; text)>` holds lists of that arity and those types,
    /// compared item by item, printed in the quarb form; never
    /// inferred, it arises by declaration or as the flattened index.
    Tuple(std::sync::Arc<Vec<ColumnType>>),
    /// A LIST column (spec: The Table, "List columns"; the user's
    /// words of 2026-12-08, AS163: "Let's explore allowing
    /// homogenous lists <@(int)> as a column type", and of 12-09:
    /// "Let's start with the list column type"): its cells are
    /// lists of any length whose items are of the one scalar type,
    /// compared item by item, printed in the quarb form. The items
    /// are scalars: a list of lists or of tuples is no column type.
    /// It is written with the list sigil on the column's name and
    /// the items' type in the bracket, `:@marks<int>` (rulings
    /// AS220 and AS221 of 12-09: "the sigil is in the column
    /// :@marks, no need in the type <int>"); `@(int)` is the word
    /// `| type` answers, and no spelling of the header. Declared, a
    /// scalar is a list of one; undeclared, a column whose every
    /// cell that is not null is a list is one (IM26, "inferred as
    /// well").
    List(std::sync::Arc<ColumnType>),
    /// A UNIT column (spec: Projectors, the unit trait, ruling
    /// 2026-11-08), declared only: `t<_h>` holds quantities of the
    /// unit's dimension written in the unit — a quantity converted
    /// on the fly, its base value untouched, a bare number or
    /// numeric text minted in the unit; never inferred (a column of
    /// quantities infers `quantity`). The word is the unit with the
    /// underscore a quantity writes, `_h`.
    Unit(std::sync::Arc<str>),
    /// An OFFSET column (spec: Projectors, the offset trait, ruling
    /// 2026-11-10), declared only: `at<+02:00>` holds instants
    /// written at that offset from UTC, in minutes east. An instant
    /// written with no offset is declared at it (its wall time
    /// stays, its point on the timeline moves); one that has an
    /// offset or `Z` is displayed at it, the point untouched. Never
    /// inferred (a column of instants infers `instant`). The word is
    /// the offset as an instant writes it, `+02:00`, and `Z` for UTC.
    Offset(i16),
}

/// The widest offset from UTC an instant is written at, in minutes:
/// eighteen hours either way.
pub const MAX_OFFSET_MIN: i16 = 18 * 60;

/// An offset as an instant writes it: `Z` for UTC, else `±hh:mm`.
pub fn offset_spelling(minutes: i16) -> String {
    if minutes == 0 {
        return "Z".to_string();
    }
    let sign = if minutes < 0 { '-' } else { '+' };
    let m = minutes.unsigned_abs();
    format!("{sign}{:02}:{:02}", m / 60, m % 60)
}

/// The offset a word names: `Z` and `UTC` and a zero are UTC; a
/// signed count of hours, `+2`, `-5`, `+02`; hours and minutes,
/// `+02:00`, `+05:30`. `None` for a word of another shape; an error
/// for a word of this shape that names no offset (minutes past 59,
/// an offset beyond eighteen hours).
pub fn offset_word(word: &str) -> Option<Result<i16, String>> {
    let w = word.trim();
    if w == "Z" || w.eq_ignore_ascii_case("utc") {
        return Some(Ok(0));
    }
    let (sign, rest) = match w.chars().next()? {
        '+' => (1i32, &w[1..]),
        '-' => (-1i32, &w[1..]),
        '−' => (-1i32, &w['−'.len_utf8()..]),
        _ => return None,
    };
    let (h, m) = match rest.split_once(':') {
        Some((h, m)) => (h, Some(m)),
        None => (rest, None),
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(h) || m.is_some_and(|m| !digits(m)) {
        return None;
    }
    if h.len() > 2 || m.is_some_and(|m| m.len() != 2) {
        return Some(Err(format!(
            "'{w}' names no offset: the hours are one or two digits and the minutes two \
             ('+2', '+02:00', '+05:30')"
        )));
    }
    let hours: i32 = h.parse().ok()?;
    let minutes: i32 = m.map_or(Some(0), |m| m.parse().ok())?;
    if minutes > 59 {
        return Some(Err(format!(
            "'{w}' names no offset: the minutes run to 59 ('+05:30')"
        )));
    }
    let total = sign * (hours * 60 + minutes);
    if total.abs() > i32::from(MAX_OFFSET_MIN) {
        return Some(Err(format!(
            "'{w}' names no offset: an offset from UTC is at most eighteen hours either way \
             ('+02:00', '-05:00', '+05:30'; 'Z' for UTC)"
        )));
    }
    Some(Ok(total as i16))
}

/// A value under an offset trait (ruling 2026-11-10): an instant
/// written with no offset is DECLARED at it, the wall time kept and
/// the point of the timeline moved (10:00 under `+02:00` is 08:00
/// UTC); one written with an offset or `Z` is DISPLAYED at it, the
/// point kept. A date is an offset-less midnight, so it reads as its
/// midnight there. Text is read as the instant it spells. `None` for
/// a value that is no instant: a number is no instant here (the
/// `<instant>` cast reads an epoch, and what it answers is `Z`).
pub fn cast_offset(v: &Value, minutes: i16) -> Option<Value> {
    let at = |secs: i64, nanos: u32, written: Option<i16>, calendar| {
        let secs = match written {
            // declared: the wall time stays
            None => secs.saturating_sub(i64::from(minutes) * 60),
            // displayed: the point stays
            Some(_) => secs,
        };
        Value::Instant {
            secs,
            nanos,
            offset_min: Some(minutes),
            calendar,
        }
    };
    match v {
        Value::Null => Some(Value::Null),
        Value::Instant {
            secs,
            nanos,
            offset_min,
            calendar,
        } => Some(at(*secs, *nanos, *offset_min, *calendar)),
        Value::Str(s) => crate::temporal::parse_iso(s)
            .map(|(secs, nanos, written)| at(secs, nanos, written, Default::default())),
        _ => None,
    }
}

impl ColumnType {
    /// The unit a unit column is declared in, `None` for every other
    /// type.
    pub fn unit(&self) -> Option<&str> {
        match self {
            ColumnType::Unit(u) => Some(u),
            _ => None,
        }
    }

    /// The offset an offset column is declared at, in minutes east
    /// of UTC; `None` for every other type.
    pub fn offset(&self) -> Option<i16> {
        match self {
            ColumnType::Offset(m) => Some(*m),
            _ => None,
        }
    }

    /// The type's word, as `| type` lists it (`(int; text)` for a
    /// tuple).
    pub fn word(&self) -> String {
        match self {
            ColumnType::Boolean => "bool".to_string(),
            ColumnType::Integer => "int".to_string(),
            ColumnType::Float => "float".to_string(),
            ColumnType::Instant => "instant".to_string(),
            ColumnType::Duration => "duration".to_string(),
            ColumnType::Period => "period".to_string(),
            ColumnType::Quantity => "quantity".to_string(),
            ColumnType::Node => "node".to_string(),
            ColumnType::Bytes => "bytes".to_string(),
            ColumnType::Text => "text".to_string(),
            ColumnType::Unit(u) => format!("_{u}"),
            ColumnType::Offset(m) => offset_spelling(*m),
            ColumnType::Tuple(items) => {
                format!(
                    "({})",
                    items
                        .iter()
                        .map(ColumnType::word)
                        .collect::<Vec<_>>()
                        .join("; ")
                )
            }
            ColumnType::List(item) => format!("@({})", item.word()),
        }
    }

    /// The type's word in the trait brackets, `<int>`, `<_km>`: the
    /// word of [`ColumnType::word`] but for the quantity, whose
    /// canonical trait is the open unit, `<_*>` (the user's ruling of
    /// 2026-11-29, relayed by lang: "let's rule on <_*> as canonical
    /// and <quantity> becomes sugar for it"): the quantity a value
    /// writes, in its own unit. `| type` and a header's reported type
    /// keep the word.
    /// The type as a refusal says a column is declared: its word,
    /// and for a list column its items', since the declaration is
    /// written `:@marks<int>` and `@(int)` is no spelling of it.
    pub fn declared_words(&self) -> String {
        match self {
            ColumnType::List(item) => format!("a list of {}", item.word()),
            other => other.word().to_string(),
        }
    }

    pub fn trait_word(&self) -> String {
        match self {
            ColumnType::Quantity => "_*".to_string(),
            ColumnType::Tuple(items) => format!(
                "({})",
                items
                    .iter()
                    .map(ColumnType::trait_word)
                    .collect::<Vec<_>>()
                    .join("; ")
            ),
            ColumnType::List(item) => format!("@({})", item.trait_word()),
            other => other.word(),
        }
    }

    /// The type named by its word, as a declared header names it
    /// (`#(--header=@(:age<int>))`); a tuple by its words in
    /// parentheses, `(int; text)`; `None` for no such word.
    pub fn from_word(word: &str) -> Option<ColumnType> {
        // `_*` — the open unit, the quantity's trait in its canonical
        // spelling (ruling 2026-11-29); `quantity` names the same type
        if word == "_*" {
            return Some(ColumnType::Quantity);
        }
        // `_h` — the unit trait's word (ruling 2026-11-08): the
        // underscore a quantity writes, then a unit expression; that
        // the unit is one the run knows is the parser's check
        if let Some(u) = word.strip_prefix('_') {
            // (a unit that only divides among them, `_1/s`, the
            // ruling L89 of 2026-12-21: `<_1/s>` was refused as no
            // type)
            return crate::value::quantity::unit_shaped(u).then(|| ColumnType::Unit(u.into()));
        }
        // `+02:00`, `+2`, `Z`, `UTC` — the offset trait's word (ruling
        // 2026-11-10): the offset an instant is written at
        if let Some(m) = offset_word(word) {
            return m.ok().map(ColumnType::Offset);
        }
        // `@(int)` — the list type's word: one scalar type in the
        // list's own parentheses (no list of lists, none of tuples)
        if let Some(inner) = word.strip_prefix("@(").and_then(|w| w.strip_suffix(')')) {
            return ColumnType::from_word(inner.trim())
                .filter(|item| !matches!(item, ColumnType::Tuple(_) | ColumnType::List(_)))
                .map(|item| ColumnType::List(std::sync::Arc::new(item)));
        }
        if let Some(inner) = word.strip_prefix('(').and_then(|w| w.strip_suffix(')')) {
            let items: Option<Vec<ColumnType>> = inner
                .split([';', ','])
                .map(|w| ColumnType::from_word(w.trim()))
                .collect();
            return items
                .filter(|v| !v.is_empty())
                .map(|v| ColumnType::Tuple(std::sync::Arc::new(v)));
        }
        ColumnType::ORDER.into_iter().find(|t| t.word() == word)
    }

    /// The words, in lattice order, for a refusal to list.
    pub fn words() -> Vec<String> {
        ColumnType::ORDER.iter().map(ColumnType::word).collect()
    }

    const ORDER: [ColumnType; 10] = [
        ColumnType::Boolean,
        ColumnType::Integer,
        ColumnType::Float,
        ColumnType::Instant,
        ColumnType::Duration,
        ColumnType::Period,
        ColumnType::Quantity,
        ColumnType::Node,
        ColumnType::Bytes,
        ColumnType::Text,
    ];

    /// The type a value is of, as a column would hold it; `None` on
    /// null.
    pub fn of_value(v: &Value) -> Option<ColumnType> {
        ColumnType::of(v)
    }

    /// The type a stored cell is of (null is of every type).
    fn of(v: &Value) -> Option<ColumnType> {
        Some(match v {
            Value::Null => return None,
            Value::Bool(_) => ColumnType::Boolean,
            Value::Int(_) => ColumnType::Integer,
            Value::Float(_) => ColumnType::Float,
            Value::Instant { .. } => ColumnType::Instant,
            Value::Quantity { base, .. } if base == "s" => ColumnType::Duration,
            Value::Period { .. } => ColumnType::Period,
            Value::Quantity { .. } => ColumnType::Quantity,
            Value::Node(_) => ColumnType::Node,
            Value::Bytes(_) => ColumnType::Bytes,
            _ => ColumnType::Text,
        })
    }
}

/// What a projector's trait brackets say of the field it names
/// (spec: Projectors, draft 166): `<int>` DECLARES the type, the
/// field then fixed to it, a value cast into it or refused; `<*>`
/// declares nothing, and `<*; float>` is the star beside the type a
/// header reports for an undeclared column, a report and no request
/// (ignored where the header is applied).
///
/// `Levels` is no trait: it is the level below an outer name in a
/// header's nested reading, `:bar:@(:A<int>; :B<int>)` (ruling
/// 2026-11-10), the projectors of the columns that stand under the
/// name, each typed as a flat header's are or holding a level of its
/// own. A projector takes brackets or a level, never both: the types
/// are the columns', and a column is a leaf.
///
/// `List` is the list sigil of a LIST column's projector, `:@marks`
/// (spec: The Table, "List columns"), with what its brackets say of
/// the ITEMS: `:@marks<int>` declares them, `:@marks<*; int>`
/// reports them, `:@marks` says nothing of them. The sigil stands
/// on the name and the items' type in the bracket (rulings AS220 and
/// AS221 of 2026-12-09), so the projector is told from a field whose
/// own name begins with the sign, `:"@type"`, by this and not by
/// its key.
#[derive(Debug, Clone, PartialEq)]
pub enum Typing {
    Declared(ColumnType),
    Star(Option<ColumnType>),
    Levels(Vec<Value>),
    List(Option<Box<Typing>>),
}

impl Typing {
    /// The brackets' text: `<int>`, `<(int; text)>`, `<*>`, `<*; float>`.
    /// A list column's are its items' (the sigil is the name's to
    /// print), and none where the projector wrote none.
    pub fn spelling(&self) -> String {
        match self {
            Typing::List(None) => String::new(),
            Typing::List(Some(items)) => items.spelling(),
            Typing::Declared(t) => format!("<{}>", t.trait_word()),
            Typing::Star(None) => "<*>".to_string(),
            Typing::Star(Some(t)) => format!("<*; {}>", t.word()),
            Typing::Levels(below) => format!(
                ":@({})",
                below
                    .iter()
                    .map(Value::to_quarb)
                    .collect::<Vec<_>>()
                    .join("; ")
            ),
        }
    }

    /// The type declared, `None` under the star. A list column's
    /// projector that declares its items declares the list of them.
    pub fn declared(&self) -> Option<ColumnType> {
        match self {
            Typing::Declared(t) => Some(t.clone()),
            Typing::Star(_) | Typing::Levels(_) | Typing::List(None) => None,
            Typing::List(Some(items)) => items
                .declared()
                .map(|item| ColumnType::List(std::sync::Arc::new(item))),
        }
    }

    /// Whether this is a list column's projector, `:@marks`.
    pub fn is_list(&self) -> bool {
        matches!(self, Typing::List(_))
    }

    /// The typing of a list column's projector over what the
    /// brackets after it say of the items.
    pub fn of_list(items: Option<Typing>) -> Typing {
        match items {
            Some(list @ Typing::List(_)) => list,
            other => Typing::List(other.map(Box::new)),
        }
    }

    /// The unit a unit trait declares (`<_h>`), `None` under a type
    /// word or the star.
    pub fn unit(&self) -> Option<&str> {
        match self {
            Typing::Declared(ColumnType::Unit(u)) => Some(u),
            _ => None,
        }
    }
}

/// `v` under the unit trait `<_unit>` (spec: Projectors, the unit
/// trait, ruling 2026-11-08) — convert's rule and the minting of
/// bare numbers: a quantity of the unit's dimension keeps its base
/// value and is written in the unit; a bare number, or numeric text,
/// is read IN the unit; quantity text reads as the quantity it
/// spells; null is null. `None` where the value does not read — a
/// quantity of another dimension (a currency a dimension of its
/// own), text that is neither a number nor a quantity, any other
/// value — and where `unit` names no unit the run knows.
pub(crate) fn cast_unit(v: &Value, unit: &str) -> Option<Value> {
    use crate::value::quantity::{parse_unit_text, scale_by, unscale_by};
    if matches!(v, Value::Null) {
        return Some(Value::Null);
    }
    // spaced text reads no opaque unit: the unit is built in or
    // declared, resolved through the run's resolver as convert's is
    let (factor, base, _, _) = parse_unit_text(&format!("1 {unit}"))?;
    let minted = |n: f64| Value::Quantity {
        value: scale_by(n, factor),
        base: base.clone(),
        written: Some((n, unit.to_string().into())),
        glued: false,
    };
    let converted = |value: f64, held: &str| {
        (held == base).then(|| Value::Quantity {
            value,
            base: base.clone(),
            written: Some((unscale_by(value, factor), unit.to_string().into())),
            glued: false,
        })
    };
    match v {
        Value::Int(n) => Some(minted(*n as f64)),
        Value::Float(x) => Some(minted(*x)),
        Value::Quantity {
            value, base: held, ..
        } => converted(*value, held),
        Value::Str(s) => {
            match crate::value::number::read(s, crate::value::number::Decimal::Canonical) {
                Some(Value::Int(n)) => Some(minted(n as f64)),
                Some(Value::Float(x)) => Some(minted(x)),
                _ => match parse_unit_text(s) {
                    Some((value, held, _, _)) => converted(value, &held),
                    // a time unit reads ISO duration text, as
                    // `<duration>` does (ruling 2026-11-10: `<_h>`
                    // refused "PT1H" and took "90 min")
                    None if base == "s" => crate::temporal::parse_span(s)
                        .and_then(|(secs, nanos)| converted(secs as f64 + nanos as f64 / 1e9, "s")),
                    None => None,
                },
            }
        }
        _ => None,
    }
}

/// A value's reading under a unit trait in value position (ruling
/// 2026-11-08): [`cast_unit`] with null where the value does not
/// read, a list item by item. Each value that does not read under
/// the unit (and is no null) is handed to `other` on its way to
/// null: the warning's matter (NOT_OF_TYPE; the user's ruling of
/// 2026-11-29, relayed by lang: "yes, the unit on a read should warn
/// too"). A unit on a read answered null in silence where a type
/// told.
pub(crate) fn unit_reading(v: Value, unit: &str, other: &mut dyn FnMut(&Value)) -> Value {
    match v {
        Value::List(items) => Value::list(
            items
                .iter()
                .map(|i| unit_reading(i.clone(), unit, other))
                .collect(),
        ),
        Value::Null => Value::Null,
        v => cast_unit(&v, unit).unwrap_or_else(|| {
            other(&v);
            Value::Null
        }),
    }
}

/// A held value under a unit trait (ruling 2026-11-21, the split by
/// ordinal): the conversion alone. A quantity of the unit's
/// dimension is written in the unit; anything else is null, a bare
/// number and numeric text among it, which [`unit_reading`] mints
/// where data is read; a list item by item. What is neither null
/// nor a quantity is handed to `other` on its way to null, with
/// whether it stood in a list: the warning's matter
/// (NOT_A_QUANTITY). A quantity of another dimension is null in
/// silence, as a null is.
pub(crate) fn unit_conversion(v: &Value, unit: &str, other: &mut dyn FnMut(&Value, bool)) -> Value {
    fn item(v: &Value, unit: &str, listed: bool, other: &mut dyn FnMut(&Value, bool)) -> Value {
        match v {
            Value::List(items) => {
                Value::list(items.iter().map(|i| item(i, unit, true, other)).collect())
            }
            quantity @ Value::Quantity { .. } => cast_unit(quantity, unit).unwrap_or(Value::Null),
            Value::Null => Value::Null,
            kind => {
                other(kind, listed);
                Value::Null
            }
        }
    }
    item(v, unit, false, other)
}

/// A value's reading under an offset trait in value position (ruling
/// 2026-11-10): [`cast_offset`] with null where the value is no
/// instant, a list item by item, as [`unit_reading`] reads a column
/// of quantities: a column of instants is converted to another
/// offset as a unit column is to another unit.
pub fn offset_reading_at(v: Value, minutes: i16) -> Value {
    match v {
        Value::List(items) => Value::list(
            items
                .iter()
                .map(|i| offset_reading_at(i.clone(), minutes))
                .collect(),
        ),
        other => cast_offset(&other, minutes).unwrap_or(Value::Null),
    }
}

/// Milliseconds from here up: 10^11 seconds is the year 5138, and
/// 10^11 milliseconds is March 1973 — no stamp in seconds reaches
/// the bound, and none in milliseconds falls under it for any date a
/// log records.
pub const EPOCH_MILLIS_FROM: f64 = 1e11;

/// A number since the epoch split into whole seconds and
/// nanoseconds under the one epoch rule (seconds; milliseconds from
/// [`EPOCH_MILLIS_FROM`] up).
pub fn epoch_split(x: f64) -> (i64, u32) {
    if x.abs() >= EPOCH_MILLIS_FROM {
        // Milliseconds: the whole seconds first, then what is left
        // of the milliseconds as nanoseconds. (Dividing by 1000 in
        // a double first left the nanoseconds as noise:
        // 1700000000123 read as …20.122999907.)
        let secs = (x / 1000.0).floor();
        let nanos = ((x - secs * 1000.0) * 1e6)
            .round()
            .clamp(0.0, 999_999_999.0) as u32;
        return (secs as i64, nanos);
    }
    let secs = x.floor();
    let nanos = ((x - secs) * 1e9).round().clamp(0.0, 999_999_999.0) as u32;
    (secs as i64, nanos)
}

/// [`epoch_split`] of an integer, in integers: a count of
/// milliseconds splits exactly, whatever its size.
pub fn epoch_split_int(n: i64) -> (i64, u32) {
    if (n as f64).abs() >= EPOCH_MILLIS_FROM {
        (n.div_euclid(1000), (n.rem_euclid(1000) * 1_000_000) as u32)
    } else {
        (n, 0)
    }
}

/// `v` cast to the declared column type `t`, `None` where it does
/// not cast: the coercion of [`coerce_cell`], a whole-valued float
/// under a declared integer (the cast is lossless), and under a
/// tuple a list of the arity whose items cast each.
pub(crate) fn cast_cell(v: &Value, t: &ColumnType) -> Option<Value> {
    if let ColumnType::Unit(u) = t {
        return cast_unit(v, u);
    }
    if let ColumnType::Offset(m) = t {
        return cast_offset(v, *m);
    }
    if let ColumnType::Tuple(items) = t {
        if matches!(v, Value::Null) {
            return Some(Value::Null);
        }
        let Value::List(cells) = v else { return None };
        if cells.len() != items.len() {
            return None;
        }
        let cast: Option<Vec<Value>> = cells
            .iter()
            .zip(items.iter())
            .map(|(c, ty)| cast_cell(c, ty))
            .collect();
        return cast.map(Value::list);
    }
    // a list: every item cast to the items' type, whatever the
    // length; a scalar is a list of one (a header that repeats in
    // one message and stands once in the next, `::cc<@(text)>`).
    // An item is a scalar or null: a structure among them does not
    // cast, where text, the top, would have taken its spelling.
    if let ColumnType::List(item) = t {
        let scalar = |c: &Value| {
            !matches!(
                c,
                Value::List(_) | Value::Record(_) | Value::Table(_) | Value::Foreign(_)
            )
        };
        return match v {
            Value::Null => Some(Value::Null),
            Value::List(cells) => cells
                .iter()
                .map(|c| scalar(c).then(|| cast_cell(c, item)).flatten())
                .collect::<Option<Vec<Value>>>()
                .map(Value::list),
            one if scalar(one) => cast_cell(one, item).map(|c| Value::list(vec![c])),
            _ => None,
        };
    }
    coerce_cell(v, t).or_else(|| match (v, t) {
        (Value::Float(f), ColumnType::Integer) if f.fract() == 0.0 && f.abs() < 9.0e15 => {
            Some(Value::Int(*f as i64))
        }
        // the text of a whole-valued float, as the float itself
        // (ruling 2026-11-10: `<int>` cast 3.0, "3" and " 3 " and
        // refused "3.0"); inference never does, so a column of such
        // text is a float column
        (Value::Str(s), ColumnType::Integer) => {
            match crate::value::number::read(s, crate::value::number::Decimal::Canonical) {
                Some(Value::Float(f)) if f.fract() == 0.0 && f.abs() < 9.0e15 => {
                    Some(Value::Int(f as i64))
                }
                _ => None,
            }
        }
        // the <instant> cast reads a number since the epoch as
        // `datetime` does (ruling 2026-11-08); inference never does,
        // so a column of numbers stays numeric
        (Value::Int(n), ColumnType::Instant) => Some(Value::from_epoch_int(*n)),
        (Value::Float(f), ColumnType::Instant) if f.is_finite() => Some(Value::from_epoch(*f)),
        (Value::Str(s), ColumnType::Instant) => Value::from_epoch_text(s),
        _ => None,
    })
}

/// The cell as a refusal shows it: a text quoted, the rest in its
/// display form.
pub(crate) fn held_text(c: &Value) -> String {
    match c {
        Value::Str(s) => format!("\"{s}\""),
        other => other.display_form(),
    }
}

/// A text cell coerced to a column type (spec: The Table): what
/// `coerce_cell` does for a text value, read off the text itself —
/// the one-pass typed build parses a cell from its bytes, no value
/// made first.
pub(crate) fn coerce_text(s: &str, t: &ColumnType) -> Option<Value> {
    use ColumnType as T;
    match t {
        T::Tuple(_) | T::List(_) => None,
        T::Unit(u) => cast_unit(&Value::Str(s.to_string()), u),
        T::Offset(m) => cast_offset(&Value::Str(s.to_string()), *m),
        T::Boolean => match s {
            "true" => Some(Value::Bool(true)),
            "false" => Some(Value::Bool(false)),
            _ => None,
        },
        T::Integer => match crate::value::number::read(s, crate::value::number::Decimal::Canonical)
        {
            Some(n @ Value::Int(_)) => Some(n),
            _ => None,
        },
        T::Float => match crate::value::number::read(s, crate::value::number::Decimal::Canonical) {
            Some(Value::Int(n)) => Some(Value::Float(n as f64)),
            Some(f @ Value::Float(_)) => Some(f),
            _ => None,
        },
        T::Instant => {
            crate::temporal::parse_iso(s).map(|(secs, nanos, offset_min)| Value::Instant {
                secs,
                nanos,
                offset_min,
                calendar: Default::default(),
            })
        }
        T::Duration => crate::temporal::parse_span(s)
            .map(|(secs, nanos)| Value::seconds(secs, nanos))
            .or_else(|| {
                crate::value::quantity::parse_unit_text(s)
                    .filter(|(_, base, ..)| base == "s")
                    .map(|(value, base, wv, wu)| Value::Quantity {
                        value,
                        base,
                        written: Some((wv, wu.into())),
                        glued: false,
                    })
            }),
        T::Period => crate::period::Period::parse(s).map(Value::period),
        T::Quantity => {
            crate::value::quantity::parse_unit_text(s).map(|(value, base, mag, unit)| {
                Value::Quantity {
                    value,
                    base,
                    written: Some((mag, unit.into())),
                    glued: false,
                }
            })
        }
        T::Node | T::Bytes => None,
        T::Text => Some(Value::Str(s.to_string())),
    }
}

/// `v` coerced to the column type `t`, `None` where it has no such
/// reading. Text that reads as a type counts as that type; a
/// boolean reads as 1 and 0 among integers, an integer as a float;
/// every scalar has a text form.
fn coerce_cell(v: &Value, t: &ColumnType) -> Option<Value> {
    use ColumnType as T;
    if matches!(v, Value::Null) {
        return Some(Value::Null);
    }
    if let Value::Str(s) = v {
        return coerce_text(s, t);
    }
    match t {
        // a tuple and a list are cast, never coerced: see `cast_cell`
        T::Tuple(_) | T::List(_) => None,
        T::Unit(u) => cast_unit(v, u),
        T::Offset(m) => cast_offset(v, *m),
        T::Boolean => match v {
            Value::Bool(_) => Some(v.clone()),
            Value::Str(s) if s == "true" => Some(Value::Bool(true)),
            Value::Str(s) if s == "false" => Some(Value::Bool(false)),
            _ => None,
        },
        T::Integer => match v {
            Value::Bool(b) => Some(Value::Int(i64::from(*b))),
            Value::Int(_) => Some(v.clone()),
            Value::Str(_) => match v.numeric_reading() {
                Some(n @ Value::Int(_)) => Some(n),
                _ => None,
            },
            _ => None,
        },
        T::Float => match v {
            Value::Bool(b) => Some(Value::Float(if *b { 1.0 } else { 0.0 })),
            Value::Int(n) => Some(Value::Float(*n as f64)),
            Value::Float(_) => Some(v.clone()),
            Value::Str(_) => match v.numeric_reading() {
                Some(Value::Int(n)) => Some(Value::Float(n as f64)),
                Some(f @ Value::Float(_)) => Some(f),
                _ => None,
            },
            _ => None,
        },
        T::Instant => match v {
            Value::Instant { .. } => Some(v.clone()),
            Value::Str(s) => {
                crate::temporal::parse_iso(s).map(|(secs, nanos, offset_min)| Value::Instant {
                    secs,
                    nanos,
                    offset_min,
                    calendar: Default::default(),
                })
            }
            _ => None,
        },
        T::Duration => match v {
            q if q.is_duration() => Some(q.clone()),
            Value::Str(s) => crate::temporal::parse_span(s)
                .map(|(secs, nanos)| Value::seconds(secs, nanos))
                .or_else(|| {
                    crate::value::quantity::parse_unit_text(s)
                        .filter(|(_, base, ..)| base == "s")
                        .map(|(value, base, wv, wu)| Value::Quantity {
                            value,
                            base,
                            written: Some((wv, wu.into())),
                            glued: false,
                        })
                }),
            _ => None,
        },
        T::Period => match v {
            Value::Period { .. } => Some(v.clone()),
            Value::Str(s) => crate::period::Period::parse(s).map(Value::period),
            _ => None,
        },
        T::Quantity => match v {
            Value::Quantity { .. } => Some(v.clone()),
            Value::Str(s) => {
                crate::value::quantity::parse_unit_text(s).map(|(value, base, mag, unit)| {
                    Value::Quantity {
                        value,
                        base,
                        written: Some((mag, unit.into())),
                        glued: false,
                    }
                })
            }
            _ => None,
        },
        // a reference stays one; nothing else is a node
        T::Node => match v {
            Value::Node(_) => Some(v.clone()),
            _ => None,
        },
        // bytes stay bytes; nothing else is bytes
        T::Bytes => match v {
            Value::Bytes(_) => Some(v.clone()),
            _ => None,
        },
        T::Text => Some(match v {
            Value::Str(_) => v.clone(),
            other => Value::Str(other.to_string()),
        }),
    }
}

/// The column typed as `type_column` types a vector of cells — the
/// least type in order every non-null cell coerces to, the cells
/// stored coerced — read off the column as held, one cell at a time.
fn type_raw(col: &Column) -> Column {
    let n = col.len();
    // a list column: the items of all its cells typed together
    if col.any_cell(|c| matches!(c, Value::List(_))) {
        let cells: Vec<Value> = (0..n).map(|i| col.get(i)).collect();
        if let Some((_, typed)) = type_list_column(&cells) {
            let mut out = Column::Null(0);
            typed.into_iter().for_each(|c| out.push(c));
            return out;
        }
    }
    'types: for t in ColumnType::ORDER {
        let mut out = Column::Null(0);
        let mut base: Option<String> = None;
        for i in 0..n {
            let Some(v) = coerce_cell(&col.get(i), &t) else {
                continue 'types;
            };
            if t == ColumnType::Quantity
                && let Value::Quantity { base: b, .. } = &v
            {
                match &base {
                    Some(first) if first != b => continue 'types,
                    Some(_) => {}
                    None => base = Some(b.clone()),
                }
            }
            out.push(v);
        }
        return out;
    }
    unreachable!("text is the top: every scalar has a text form")
}

/// One column typed: the first type of the order every non-null
/// cell coerces to, and the cells coerced. A quantity column is of
/// one dimension; cells of several fall through to text. An
/// all-null column is text.
pub(crate) fn type_column(cells: Vec<Value>) -> (ColumnType, Vec<Value>) {
    for t in ColumnType::ORDER {
        let coerced: Option<Vec<Value>> = cells.iter().map(|c| coerce_cell(c, &t)).collect();
        let Some(coerced) = coerced else { continue };
        if t == ColumnType::Quantity {
            let mut bases = coerced.iter().filter_map(|c| match c {
                Value::Quantity { base, .. } => Some(base.as_str()),
                _ => None,
            });
            if let Some(first) = bases.next()
                && bases.any(|b| b != first)
            {
                continue;
            }
        }
        return (t, coerced);
    }
    unreachable!("text is the top: every scalar has a text form")
}

/// One row of a table, read by ordinal (the columnar round,
/// 2026-11-06): a view, its cells made on read, so a row costs
/// nothing to hand out whatever the table's storage.
#[derive(Clone, Copy)]
pub struct Row<'a> {
    table: &'a Table,
    i: usize,
}

impl<'a> Row<'a> {
    /// The cell in column `j`, null past the row's end.
    pub fn get(&self, j: usize) -> Value {
        self.table.cell(self.i, j)
    }

    /// The row's position (0-based).
    pub fn index(&self) -> usize {
        self.i
    }

    /// The cells of the row, as many as the table is wide.
    pub fn cells(&self) -> Vec<Value> {
        (0..self.table.width()).map(|j| self.get(j)).collect()
    }

    /// The row's cells in order.
    pub fn iter(&self) -> impl Iterator<Item = Value> + use<'a> {
        let (t, i) = (self.table, self.i);
        (0..t.width()).map(move |j| t.cell(i, j))
    }

    pub fn len(&self) -> usize {
        self.table.width()
    }

    pub fn is_empty(&self) -> bool {
        self.table.width() == 0
    }
}

/// The refusal of a read naming a column a table lacks: the name
/// and the columns there are; on a table without a header the
/// columns go by ordinal.
pub(crate) fn no_column(name: &str, columns: &[String], headed: bool) -> String {
    if headed {
        format!("no column '{name}' (the columns: {})", columns.join(", "))
    } else {
        format!(
            "'{name}' names no column: the table has no header, its columns go by ordinal (1 to {})",
            columns.len()
        )
    }
}

impl Table {
    /// A table assembled from its parts as given — the cells kept
    /// as they are, no typing pass (the builders that carry a
    /// table's own cells and declarations over to a new shape).
    pub fn assemble(
        header: Option<Vec<String>>,
        rows: Vec<Vec<Value>>,
        declared: Vec<Option<ColumnType>>,
        index: usize,
        name: Option<String>,
    ) -> Table {
        let w = match &header {
            Some(h) => h.len(),
            None => rows.first().map_or(0, Vec::len),
        };
        let mut columns = vec![Column::Null(0); w];
        let mut n = 0;
        for row in rows {
            let mut cells = row.into_iter();
            for col in columns.iter_mut() {
                col.push(cells.next().unwrap_or(Value::Null));
            }
            n += 1;
        }
        Table {
            header,
            columns,
            n,
            declared,
            index,
            name,
            levels: false,
        }
    }

    /// [`Table::assemble`] with the levels mark of the table the
    /// parts are taken from.
    pub fn assemble_levelled(
        levels: bool,
        header: Option<Vec<String>>,
        rows: Vec<Vec<Value>>,
        declared: Vec<Option<ColumnType>>,
        index: usize,
        name: Option<String>,
    ) -> Table {
        Table::assemble(header, rows, declared, index, name).with_levels(levels)
    }

    /// How many rows the table holds.
    pub fn n_rows(&self) -> usize {
        self.n
    }

    /// The cell at row `i`, column `j` (0-based), null where the
    /// table has none.
    pub fn cell(&self, i: usize, j: usize) -> Value {
        self.columns.get(j).map_or(Value::Null, |c| c.get(i))
    }

    /// The rows in order, each a view.
    pub fn rows(&self) -> impl Iterator<Item = Row<'_>> + '_ {
        (0..self.n_rows()).map(move |i| Row { table: self, i })
    }

    /// Row `i` (0-based) as a view, `None` past the end.
    pub fn row_at(&self, i: usize) -> Option<Row<'_>> {
        (i < self.n_rows()).then_some(Row { table: self, i })
    }

    /// Row `i`'s cells, owned, as many as the table is wide.
    pub fn row_cells(&self, i: usize) -> Vec<Value> {
        self.row_at(i).map(|r| r.cells()).unwrap_or_default()
    }

    /// Every row's cells, owned: the row-form copy of the table.
    pub fn rows_vec(&self) -> Vec<Vec<Value>> {
        self.rows().map(|r| r.cells()).collect()
    }

    /// The rows at `idx`, in that order, under the same header,
    /// declarations, index and name: a gather per column. A selection
    /// of rows keeps every column's type (ruling 2026-11-06): the
    /// typing pass ran when the table was built, and runs again only
    /// under `autocast`.
    pub fn take_rows(&self, idx: &[usize]) -> Table {
        Table {
            header: self.header.clone(),
            columns: self.columns.iter().map(|c| c.take(idx)).collect(),
            n: idx.len(),
            declared: self.declared.clone(),
            index: self.index,
            name: self.name.clone(),
            levels: self.levels,
        }
    }

    /// The part of the table a fold over its rows hands its command
    /// (spec: Table Construction, "The fold over the rows"): the rows
    /// at `rows`, in that order, under the columns at `columns`, in
    /// that order, the first `index` of those the index. A gather
    /// per column: every column keeps its type and its declaration,
    /// as a selection of rows keeps them.
    pub(crate) fn take_part(&self, rows: &[usize], columns: &[usize], index: usize) -> Table {
        let declared: Vec<Option<ColumnType>> =
            columns.iter().map(|&j| self.declaration(j)).collect();
        let declared = match declared.iter().any(Option::is_some) {
            true => declared,
            false => Vec::new(),
        };
        let header: Option<Vec<String>> = self
            .header
            .as_ref()
            .map(|h| columns.iter().map(|&j| h[j].clone()).collect());
        let index = index.min(columns.len());
        // (a header wider than the cells held: the part is built
        // from the cells as they are read, null where there is none)
        if columns.iter().any(|&j| j >= self.columns.len()) {
            let body: Vec<Vec<Value>> = rows
                .iter()
                .map(|&i| columns.iter().map(|&j| self.cell(i, j)).collect())
                .collect();
            return Table::assemble(header, body, declared, index, self.name.clone())
                .with_levels(self.levels);
        }
        Table {
            header,
            columns: columns
                .iter()
                .map(|&j| self.columns[j].take(rows))
                .collect(),
            n: rows.len(),
            declared,
            index,
            name: self.name.clone(),
            levels: self.levels,
        }
    }

    /// Rows kept from this table, in row form, under the same header,
    /// declarations, index and name, the columns' types kept (ruling
    /// 2026-11-06): the row-selecting commands' rebuild.
    pub fn keep_rows(&self, rows: Vec<Vec<Value>>) -> Table {
        Table::assemble(
            self.header.clone(),
            rows,
            self.declared.clone(),
            self.index,
            self.name.clone(),
        )
        .with_levels(self.levels)
    }

    /// `-c|--cast=:col<type>` (ruling 2026-11-06): the named columns
    /// declared and their cells cast into the declaration, as
    /// `map(<type>; --to=:col)` casts them after the build; a cell
    /// that does not cast refuses naming the column and the row.
    pub fn cast_columns(&self, casts: &[(String, ColumnType)]) -> Result<Table, String> {
        let mut t = self.clone();
        for (name, ty) in casts {
            let Some(j) = (0..t.width()).find(|&j| t.column_name(j) == *name) else {
                return Err(format!(
                    "--cast names column '{name}', and the table has no such column (its columns: {})",
                    (0..t.width())
                        .map(|j| t.column_name(j))
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            };
            let mut b = ColumnBuilder::new(0, Some(ty.clone()));
            for i in 0..t.n {
                b.push(t.columns[j].get(i));
            }
            match b.finish() {
                Ok(col) => t.columns[j] = col,
                Err((i, held)) => {
                    return Err(format!(
                        "column '{name}' is declared {}, and row {} holds {held}, which does not cast to it",
                        ty.declared_words(),
                        i + 1
                    ));
                }
            }
            if t.declared.len() < t.width() {
                t.declared.resize(t.width(), None);
            }
            t.declared[j] = Some(ty.clone());
        }
        Ok(t)
    }

    /// A column prepended to the table as it stands — `autoindex`'s
    /// labels, `-a`'s ordinals — the other columns untouched (an index
    /// the table had becomes a plain column, as before: the caller sets
    /// the index), the new column declared as `declared` says.
    pub fn prepend_column(
        &self,
        name: String,
        cells: Vec<Value>,
        declared: Option<ColumnType>,
    ) -> Table {
        let mut col = Column::Null(0);
        for c in cells {
            col.push(c);
        }
        let mut columns = Vec::with_capacity(self.columns.len() + 1);
        columns.push(col);
        columns.extend(self.columns.iter().cloned());
        let mut header: Vec<String> = Vec::with_capacity(columns.len());
        header.push(name);
        header.extend((0..self.width()).map(|j| self.column_name(j)));
        let mut decl: Vec<Option<ColumnType>> = Vec::with_capacity(columns.len());
        decl.push(declared);
        decl.extend((0..self.width()).map(|j| self.declaration(j)));
        if decl.iter().all(Option::is_none) {
            decl.clear();
        }
        Table {
            header: Some(header),
            columns,
            n: self.n,
            declared: decl,
            index: 0,
            name: self.name.clone(),
            levels: self.levels,
        }
    }

    /// The table with column `j` holding `cells`, one per row, kept
    /// as they are, and declared as `declared` says; the other
    /// columns untouched.
    pub(crate) fn with_column(
        &self,
        j: usize,
        cells: Vec<Value>,
        declared: Option<ColumnType>,
    ) -> Table {
        let mut t = self.clone();
        let mut col = Column::Null(0);
        for c in cells {
            col.push(c);
        }
        t.columns[j] = col;
        if t.declared.len() < t.width() {
            t.declared.resize(t.width(), None);
        }
        t.declared[j] = declared;
        if t.declared.iter().all(Option::is_none) {
            t.declared.clear();
        }
        t
    }

    /// `autocast` (ruling 2026-11-06): the undeclared columns typed
    /// again from the cells present, by the rule of the build — every
    /// one, or those at `only`; a declared column stays as declared,
    /// a column of projectors stays.
    pub fn autocast(&self, only: Option<&[usize]>) -> Table {
        let mut t = self.clone();
        for j in 0..t.columns.len() {
            if only.is_some_and(|o| !o.contains(&j))
                || t.declaration(j).is_some()
                || t.columns[j].any_cell(|c| matches!(c, Value::Projection { .. }))
            {
                continue;
            }
            t.columns[j] = type_raw(&t.columns[j]);
        }
        t
    }

    /// Column `j`'s cells, owned, one per row.
    pub fn column_cells(&self, j: usize) -> Vec<Value> {
        self.columns
            .get(j)
            .map_or_else(|| vec![Value::Null; self.n], Column::to_values)
    }
}

impl Table {
    /// A table built from its header and rows, the columns typed
    /// (spec: The Table): each column takes the least type every
    /// non-null cell coerces to, and its cells are stored coerced,
    /// so a column of digit strings is an integer column that
    /// prints its numbers bare. The rows are expected flat and of
    /// one width; the one routine every builder of a table calls.
    /// Every column is undeclared.
    pub fn new(header: Option<Vec<String>>, rows: Vec<Vec<Value>>) -> Table {
        Table::built(header, rows, Vec::new())
            .unwrap_or_else(|_| unreachable!("no column is declared"))
    }

    /// A table built under a declared header (spec: The Table,
    /// `#(--header=@(:a<int>; :b))`): a column declared with a type
    /// has every cell cast to it, and a cell that does not cast
    /// refuses the build naming the column and the first offending
    /// row; a column declared without a type is typed as `new` types
    /// it. The rows are expected flat and of the header's width.
    pub fn declared(
        header: Vec<(String, Option<ColumnType>)>,
        rows: Vec<Vec<Value>>,
    ) -> Result<Table, String> {
        let names: Vec<String> = header.iter().map(|(n, _)| n.clone()).collect();
        let declared: Vec<Option<ColumnType>> = header.iter().map(|(_, t)| t.clone()).collect();
        Table::typed(Some(names), rows, declared)
    }

    /// The one builder (spec: The Table, "Columns", draft 166): the
    /// header, the rows, and the declaration per column (`declared`
    /// shorter than the width is padded with undeclared columns).
    /// A declared column has every cell cast into its type, a cell
    /// that does not cast refusing by column and row; an undeclared
    /// column takes the least type its cells coerce to. Rows
    /// shorter than the width are null-padded.
    ///
    /// A table is flat (spec: The Table): a cell that is a
    /// structure refuses the build by its row and column, as the
    /// constructors refuse it. Until 0.78 the typing pass wrote such
    /// a cell as the structure's text and said nothing, wherever the
    /// cells were computed: a table projector's expression item,
    /// `map` over a table, a scalar command that answers a list, a
    /// default that is one (lang's finding of 2026-12-07).
    pub fn typed(
        header: Option<Vec<String>>,
        rows: Vec<Vec<Value>>,
        declared: Vec<Option<ColumnType>>,
    ) -> Result<Table, String> {
        if let Some(why) =
            crate::stdlib::unflat_cell_refusal(header.as_deref().unwrap_or(&[]), &rows, |j| {
                matches!(
                    declared.get(j),
                    Some(Some(ColumnType::Tuple(_) | ColumnType::List(_)))
                )
            })
        {
            return Err(why);
        }
        Table::built(header, rows, declared)
    }

    /// The build behind [`Table::typed`], its cells not looked at:
    /// for [`Table::new`], whose callers make their own cells and
    /// cannot refuse.
    fn built(
        header: Option<Vec<String>>,
        rows: Vec<Vec<Value>>,
        mut declared: Vec<Option<ColumnType>>,
    ) -> Result<Table, String> {
        let w = match &header {
            Some(h) => h.len(),
            None => rows.first().map_or(0, Vec::len),
        };
        declared.resize(w, None);
        if declared.iter().all(Option::is_none) {
            declared.clear();
        }
        let mut b = TableBuilder::shaped(header, declared);
        for row in rows {
            b.push_row(row);
        }
        b.finish()
    }

    /// The typing pass over the columns as held (spec: The Table):
    /// a declared column casts every cell to its declaration or
    /// refuses naming the row; a column of projectors stays; any
    /// other column takes the least type every non-null cell
    /// coerces to, its cells stored coerced.
    pub(crate) fn retyped(mut self) -> Result<Table, String> {
        if self.n == 0 {
            return Ok(self);
        }
        for j in 0..self.columns.len() {
            let coerced = match self.declared.get(j).cloned().flatten() {
                Some(ty) => {
                    let mut out = Column::Null(0);
                    for i in 0..self.n {
                        let c = self.columns[j].get(i);
                        match cast_cell(&c, &ty) {
                            Some(v) => out.push(v),
                            None => {
                                return Err(format!(
                                    "column '{}' is declared {}, and row {} holds {}, which does not cast to it",
                                    self.column_name(j),
                                    ty.declared_words(),
                                    i + 1,
                                    held_text(&c),
                                ));
                            }
                        }
                    }
                    out
                }
                // a column of projectors is a projector table's (held,
                // read where it is applied): its cells stay projectors
                None if self.columns[j].any_cell(|c| matches!(c, Value::Projection { .. })) => {
                    continue;
                }
                None => type_raw(&self.columns[j]),
            };
            self.columns[j] = coerced;
        }
        Ok(self)
    }

    /// The table with new rows under the same header and the same
    /// declarations (spec: The Table, "Columns"): what every command
    /// that keeps the columns and changes the cells rebuilds through
    /// — a declared column casts the new cells or refuses naming it,
    /// an undeclared one re-types by its cells.
    pub fn rebuild(&self, rows: Vec<Vec<Value>>) -> Result<Table, String> {
        Table::typed(self.header.clone(), rows, self.declared.clone()).map(|t| {
            t.with_index(self.index)
                .with_name(self.name.clone())
                .with_levels(self.levels)
        })
    }

    /// The table with `n` leading columns as its index (0 none).
    pub fn with_index(mut self, n: usize) -> Table {
        self.index = n.min(self.width());
        self
    }

    /// `| #` with no option: the index role dropped.
    pub fn drop_index(self) -> Table {
        self.with_index(0)
    }

    /// The table indexed by the named column (spec: The Table, "The
    /// index"): the column moved first, declared where the projector
    /// declares it, and marked the index; a name the table lacks
    /// refuses. On the array face the name is an ordinal.
    pub fn indexed_by(&self, name: &str, ty: Option<ColumnType>) -> Result<Table, String> {
        self.indexed_by_levels(&[(name.to_string(), ty)])
    }

    /// The table indexed by several columns, the levels of a
    /// composite index outer first (spec: The Table, "The index"):
    /// the columns moved first in that order, each declared where its
    /// projector declares it, and marked the index.
    pub fn indexed_by_levels(
        &self,
        levels: &[(String, Option<ColumnType>)],
    ) -> Result<Table, String> {
        let w = self.width();
        let mut order: Vec<usize> = Vec::with_capacity(w);
        for (name, _) in levels {
            let j = match &self.header {
                Some(h) => h.iter().position(|c| c == name),
                None => None,
            }
            .or_else(|| name.parse::<usize>().ok().filter(|j| *j >= 1 && *j <= w).map(|j| j - 1))
            .ok_or_else(|| {
                format!(
                    "--index names column '{name}', and the table has no such column (its columns: {})",
                    (0..w).map(|j| self.column_name(j)).collect::<Vec<_>>().join(", ")
                )
            })?;
            if order.contains(&j) {
                return Err(format!("--index names column '{name}' twice"));
            }
            order.push(j);
        }
        // a list column is no index column (spec: The Table, "List
        // columns"): a row's label is one value
        for (j, (name, ty)) in order.iter().zip(levels) {
            if self.list_column(*j) == Some(true) || matches!(ty, Some(ColumnType::List(_))) {
                return Err(format!(
                    "--index names column '{name}', a list column, and a list column is no \
                     index: a row's label is one value (explode(:@{}) gives a row for each \
                     item)",
                    crate::syntax::unparse::list_name_text(name)
                ));
            }
        }
        let n = order.len();
        let chosen = order.clone();
        order.extend((0..w).filter(|k| !chosen.contains(k)));
        let header = self
            .header
            .as_ref()
            .map(|h| order.iter().map(|k| h[*k].clone()).collect());
        let mut declared: Vec<Option<ColumnType>> =
            order.iter().map(|k| self.declaration(*k)).collect();
        for (i, (_, ty)) in levels.iter().enumerate() {
            if ty.is_some() {
                declared[i] = ty.clone();
            }
        }
        let rows = self
            .rows()
            .map(|r| order.iter().map(|k| r.get(*k)).collect())
            .collect();
        Ok(Table::typed(header, rows, declared)?
            .with_index(n)
            .with_levels(self.levels))
    }

    /// The labels (`:::index`): the index column's cells, or under a
    /// composite index the record of each row's levels keyed by the
    /// level names; `None` on a table with no index.
    pub fn labels(&self) -> Option<Vec<Value>> {
        if self.index == 0 {
            return None;
        }
        if self.index == 1 {
            return Some(self.rows().map(|r| r.get(0)).collect());
        }
        let names: Vec<String> = (0..self.index).map(|j| self.column_name(j)).collect();
        Some(
            self.rows()
                .map(|r| {
                    Value::record(
                        names
                            .iter()
                            .enumerate()
                            .map(|(j, n)| (n.clone(), r.get(j)))
                            .collect(),
                    )
                })
                .collect(),
        )
    }

    /// A row's label as one name: the levels joined by `:` (a header
    /// path), one level its text.
    pub fn label_name(&self, row: &[Value]) -> String {
        row[..self.index]
            .iter()
            .map(Record::key_text)
            .collect::<Vec<_>>()
            .join(":")
    }

    /// The level names of the index, outer first.
    pub fn level_names(&self) -> Vec<String> {
        (0..self.index).map(|j| self.column_name(j)).collect()
    }

    /// The rows whose leading levels equal `levels`, each compared
    /// as a value against its column's type.
    pub fn rows_at_levels(&self, levels: &[Value]) -> Vec<usize> {
        let types = self.types();
        let wanted: Vec<Value> = levels
            .iter()
            .enumerate()
            .map(|(j, l)| match types.get(j) {
                Some(t) => cast_cell(l, t).unwrap_or_else(|| l.clone()),
                None => l.clone(),
            })
            .collect();
        self.rows()
            .enumerate()
            .filter(|(_, r)| wanted.iter().enumerate().all(|(j, w)| r.get(j).same_key(w)))
            .map(|(i, _)| i)
            .collect()
    }

    /// The columns under the outer name `prefix` of a header with
    /// levels (spec: The Table, "Levels of the header"): `t:bar` on a
    /// header `bar:A`, `bar:B`, `baz:A` is the table of `A` and `B`
    /// under the index; `None` where no column stands under the name.
    pub fn sub_columns(&self, prefix: &str) -> Option<Table> {
        if !self.levels {
            return None;
        }
        let h = self.header.as_ref()?;
        let lead = format!("{prefix}:");
        let under: Vec<usize> = (self.index..self.width())
            .filter(|&j| h[j].starts_with(&lead))
            .collect();
        if under.is_empty() {
            return None;
        }
        let order: Vec<usize> = (0..self.index).chain(under.iter().copied()).collect();
        let header: Vec<String> = order
            .iter()
            .map(|&j| {
                if j < self.index {
                    h[j].clone()
                } else {
                    h[j][lead.len()..].to_string()
                }
            })
            .collect();
        let declared: Vec<Option<ColumnType>> =
            order.iter().map(|&j| self.declaration(j)).collect();
        let rows: Vec<Vec<Value>> = self
            .rows()
            .map(|r| order.iter().map(|&j| r.get(j)).collect())
            .collect();
        Some(
            Table::typed(Some(header), rows, declared)
                .unwrap_or_else(|_| Table::new(None, Vec::new()))
                .with_index(self.index)
                .with_levels(true),
        )
    }

    /// Whether the header has levels: its names are paths
    /// ([`Table::levels`]) and one of them has a colon.
    pub fn header_has_levels(&self) -> bool {
        self.levels
            && self
                .header
                .as_ref()
                .is_some_and(|h| h[self.index..].iter().any(|n| n.contains(':')))
    }

    /// The table with its header's names read as paths of levels, or
    /// as names ([`Table::levels`]).
    pub fn with_levels(mut self, levels: bool) -> Table {
        self.levels = levels;
        self
    }

    /// `stack` (spec: The Table, "Levels of the header"): the innermost
    /// level of the header moved into the index. A flat header makes a
    /// one-column table, `value`, indexed by the labels and the column
    /// name under `variable`; a header with levels keeps its outer
    /// levels as columns. Refused where the table has no index.
    pub fn stacked(&self) -> Result<Table, String> {
        if self.index == 0 {
            return Err("stack moves the header's innermost level into the index, and the table has no index: name one with #(-i=:col)".into());
        }
        let h = self
            .header
            .clone()
            .unwrap_or_else(|| (1..=self.width()).map(|j| j.to_string()).collect());
        let data: Vec<usize> = (self.index..self.width()).collect();
        // the innermost level of each data column's name, and what
        // stands before it
        let split = |name: &str| -> (Option<String>, String) {
            match name.rsplit_once(':').filter(|_| self.levels) {
                Some((outer, inner)) => (Some(outer.to_string()), inner.to_string()),
                None => (None, name.to_string()),
            }
        };
        let mut inner_values: Vec<String> = Vec::new();
        let mut outers: Vec<Option<String>> = Vec::new();
        for &j in &data {
            let (outer, inner) = split(&h[j]);
            if !inner_values.contains(&inner) {
                inner_values.push(inner);
            }
            if !outers.contains(&outer) {
                outers.push(outer);
            }
        }
        // The columns gathered into one hold single values or
        // lists, never both (spec: The Table, "List columns": a list
        // column "is refused by name by a consumer that needs
        // scalars"): a list column among columns of single values is
        // refused by its name, as `melt` refuses it. (The build
        // coerced the gathered column to text and a list to its
        // items in a row, `"3, 5"`, in silence: the review of
        // 2026-12-17, commands B6.)
        for outer in &outers {
            let gathered = || data.iter().copied().filter(|&j| split(&h[j]).0 == *outer);
            if gathered().any(|j| self.list_column(j) == Some(false))
                && let Some(j) = gathered().find(|&j| self.list_column(j) == Some(true))
            {
                return Err(crate::stdlib::list_column_among_singles(
                    &self.column_name(j),
                    "the columns gathered beside it hold single values",
                ));
            }
        }
        let mut header: Vec<String> = h[..self.index].to_vec();
        header.push("variable".to_string());
        let new_cols: Vec<Option<String>> = outers.clone();
        header.extend(
            new_cols
                .iter()
                .map(|o| o.clone().unwrap_or_else(|| "value".to_string())),
        );
        let mut rows: Vec<Vec<Value>> = Vec::new();
        for r in self.rows() {
            for inner in &inner_values {
                let mut row: Vec<Value> = (0..self.index).map(|j| r.get(j)).collect();
                row.push(Value::Str(inner.clone()));
                for outer in &new_cols {
                    let name = match outer {
                        Some(o) => format!("{o}:{inner}"),
                        None => inner.clone(),
                    };
                    let cell = h
                        .iter()
                        .position(|n| *n == name)
                        .map(|j| r.get(j))
                        .unwrap_or(Value::Null);
                    row.push(cell);
                }
                rows.push(row);
            }
        }
        Ok(Table::new(Some(header), rows)
            .with_index(self.index + 1)
            .with_levels(self.levels))
    }

    /// `unstack`: the innermost level of the index moved into the
    /// header. With one data column the new columns are the level's
    /// values; with several, paths `column:value`. Refused where the
    /// index has no level to move.
    pub fn unstacked(&self) -> Result<Table, String> {
        if self.index == 0 {
            return Err("unstack moves the index's innermost level into the header, and the table has no index level to move".into());
        }
        let h = self
            .header
            .clone()
            .unwrap_or_else(|| (1..=self.width()).map(|j| j.to_string()).collect());
        let k = self.index - 1;
        let data: Vec<usize> = (self.index..self.width()).collect();
        // the level's values, the outer labels and the whole labels
        // as labels are (spec: Indexed tables): equal as values, each
        // class in the order first met
        let mut value_classes = super::LabelIndex::new();
        let mut values: Vec<Value> = Vec::new();
        let mut value_of: Vec<usize> = Vec::with_capacity(self.n_rows());
        for r in self.rows() {
            let v = r.get(k);
            let (class, new) = value_classes.intern(std::slice::from_ref(&v));
            if new {
                values.push(v);
            }
            value_of.push(class);
        }
        // a label standing on several rows has no one cell to put
        // under its column: refused naming it, as a column read is
        // (ruling 2026-11-05)
        let mut seen = super::LabelIndex::new();
        for r in self.rows() {
            let key: Vec<Value> = (0..self.index).map(|j| r.get(j)).collect();
            if !seen.intern(&key).1 {
                return Err(format!(
                    "the label {} stands on several rows, so it has no one cell to put under its column: aggregate the rows first (| mean(--by=:col)), or read them with | @",
                    self.label_name(&r.cells())
                ));
            }
        }
        // Several data columns make the paths `column:value`, and
        // the header then parts every name at its colons: a title or
        // a label that holds one of its own would be parted there
        // (ruling 2026-11-10: a title is one name). Refused naming it.
        if data.len() > 1 {
            // the way out the refusal names: the constructor's slug
            // option respells a table's titles without their colons
            // (the user, 2026-11-10); a label is a cell, which the
            // slugs do not touch, and is mapped
            let titled = data
                .iter()
                .map(|&j| h[j].as_str())
                .find(|n| !self.levels && n.contains(':'))
                .map(|n| {
                    (
                        format!("the title '{n}'"),
                        "respell the titles first with the constructor's slug option \
                         (| #(--slugs))",
                    )
                });
            let labelled = values
                .iter()
                .map(Record::key_text)
                .find(|v| v.contains(':'))
                .map(|v| {
                    (
                        format!("the label '{v}'"),
                        "respell the labels first (map(…; --to=:::index))",
                    )
                });
            if let Some((what, remedy)) = titled.or(labelled) {
                return Err(format!(
                    "over several columns the header takes the paths column:value, and {what} \
                     holds a colon, which would read as a level: {remedy}, or unstack one \
                     column"
                ));
            }
        }
        let mut header: Vec<String> = h[..k].to_vec();
        for &j in &data {
            for v in &values {
                header.push(if data.len() == 1 {
                    Record::key_text(v)
                } else {
                    format!("{}:{}", h[j], Record::key_text(v))
                });
            }
        }
        // one row per distinct outer label, in first-met order
        let mut key_classes = super::LabelIndex::new();
        let mut keys: Vec<Vec<Value>> = Vec::new();
        // (outer label, level value) → the row that holds the cell:
        // one row at most, the repeated label refused above
        let mut at: std::collections::HashMap<(usize, usize), usize> =
            std::collections::HashMap::new();
        for (i, r) in self.rows().enumerate() {
            let key: Vec<Value> = (0..k).map(|j| r.get(j)).collect();
            let (class, new) = key_classes.intern(&key);
            if new {
                keys.push(key);
            }
            at.insert((class, value_of[i]), i);
        }
        let rows: Vec<Vec<Value>> = keys
            .iter()
            .enumerate()
            .map(|(class, key)| {
                let mut row = key.clone();
                for &j in &data {
                    for v in 0..values.len() {
                        row.push(match at.get(&(class, v)) {
                            Some(&i) => self.cell(i, j),
                            None => Value::Null,
                        });
                    }
                }
                row
            })
            .collect();
        Ok(Table::new(Some(header), rows)
            .with_index(k)
            .with_levels(data.len() > 1))
    }

    /// The sub-table under the first `k` levels dropped: the rows
    /// given, the leading `k` columns left out, indexed by what
    /// remains.
    pub fn sub_table(&self, rows: &[usize], k: usize) -> Table {
        let header = self.header.as_ref().map(|h| h[k..].to_vec());
        let declared: Vec<Option<ColumnType>> =
            (k..self.width()).map(|j| self.declaration(j)).collect();
        let body: Vec<Vec<Value>> = rows
            .iter()
            .map(|&i| self.row_cells(i)[k..].to_vec())
            .collect();
        Table::typed(header, body, declared)
            .unwrap_or_else(|_| {
                Table::new(
                    self.header.as_ref().map(|h| h[k..].to_vec()),
                    rows.iter()
                        .map(|&i| self.row_cells(i)[k..].to_vec())
                        .collect(),
                )
            })
            .with_index(self.index.saturating_sub(k))
            .with_levels(self.levels)
    }

    /// The rows carrying `label`, compared as a value against the
    /// index's type (a text label cast to it where it reads).
    pub fn rows_labelled(&self, label: &Value) -> Vec<usize> {
        let Some(labels) = self.labels() else {
            return Vec::new();
        };
        let ty = self.types().first().cloned();
        let wanted = match ty {
            Some(t) => cast_cell(label, &t).unwrap_or_else(|| label.clone()),
            None => label.clone(),
        };
        labels
            .iter()
            .enumerate()
            .filter(|(_, l)| l.same_key(&wanted))
            .map(|(i, _)| i)
            .collect()
    }

    /// What a read of a column the table lacks is refused with: the
    /// name and the columns there are.
    pub fn no_column(&self, name: &str) -> String {
        no_column(
            name,
            &(0..self.width())
                .map(|j| self.column_name(j))
                .collect::<Vec<_>>(),
            self.header.is_some(),
        )
    }

    /// A column by name as the table answers it: on an indexed table
    /// the RECORD of the column keyed by the labels (refused where a
    /// label repeats, naming it), on a plain table the list; a name
    /// no column bears is refused, naming the columns the table has
    /// (ruling 2026-11-11; it was null).
    pub fn column_value(&self, name: &str) -> Result<Value, String> {
        let Some(list) = self.column(name) else {
            // `t:bar` on a header with levels: the columns under the name
            return self
                .sub_columns(name)
                .map(Value::table)
                .ok_or_else(|| self.no_column(name));
        };
        let Some(labels) = self.labels() else {
            return Ok(list);
        };
        let mut seen = super::LabelIndex::new();
        for l in &labels {
            if !seen.intern(std::slice::from_ref(l)).1 {
                return Err(format!(
                    "the label {} stands on several rows, so the column '{name}' is no record keyed by it: read the rows with | @, or look the label up with [[{}]]",
                    l.to_quarb(),
                    l.to_quarb()
                ));
            }
        }
        let cells = list.into_items().unwrap_or_default();
        if self.index == 1 {
            return Ok(Value::Record(Record::keyed(
                labels.into_iter().zip(cells).collect(),
            )));
        }
        // a composite index nests the record level by level
        let levels: Vec<Vec<Value>> = self
            .rows()
            .map(|r| (0..self.index).map(|j| r.get(j)).collect())
            .collect();
        Ok(nest_levels(&levels, &cells, 0))
    }

    /// The table with new rows, infallible: as [`Table::rebuild`],
    /// and where a declared column refuses a cell the columns come
    /// back undeclared (the callers: a filter keeping rows, an
    /// ordering, a walk that cannot change a cell's type).
    pub fn with_rows(&self, rows: Vec<Vec<Value>>) -> Table {
        let kept = |t: Table| {
            t.with_index(self.index)
                .with_name(self.name.clone())
                .with_levels(self.levels)
        };
        if self.declared.is_empty() {
            return kept(Table::new(self.header.clone(), rows));
        }
        match Table::typed(self.header.clone(), rows.clone(), self.declared.clone()) {
            Ok(t) => kept(t),
            Err(_) => kept(Table::new(self.header.clone(), rows)),
        }
    }

    /// The header's name set; `column` and the empty word are none.
    pub fn with_name(mut self, name: Option<String>) -> Table {
        self.name = name.filter(|n| !n.is_empty() && n != "column");
        self
    }

    /// The column's name for a message: the header's, or the
    /// ordinal on the array face.
    pub fn column_name(&self, j: usize) -> String {
        match &self.header {
            Some(h) => h.get(j).cloned().unwrap_or_else(|| (j + 1).to_string()),
            None => (j + 1).to_string(),
        }
    }

    /// The declaration of column `j`: `Some` where it is declared.
    pub fn declaration(&self, j: usize) -> Option<ColumnType> {
        self.declared.get(j).cloned().flatten()
    }

    /// `| header` (spec: The Table, draft 166): the columns as typed
    /// projectors, a declared column with its type (`:A<int>`), an
    /// undeclared one with the star and the type inferred
    /// (`:A<*; float>`); by ordinal on a headerless table
    /// (`:1<int>`). The list is a structured projector: applied to
    /// another table it narrows and casts it. A header with levels
    /// nests by level (ruling 2026-11-10), the columns under an outer
    /// name in a list of their own, `:bar:@(:A<int>; :B<int>)`.
    pub fn header_projectors(&self) -> Vec<Value> {
        let types = self.types();
        let columns: Vec<(String, Option<Typing>)> = (0..self.width())
            .map(|j| {
                // a list column is written with the list sigil, the
                // type of its items in the bracket (spec: "List
                // columns": `:@marks<int>` declared, `:@marks<*; int>`
                // inferred)
                let typing = match (self.declaration(j), &types[j]) {
                    (Some(ColumnType::List(item)), _) => {
                        Typing::of_list(Some(Typing::Declared((*item).clone())))
                    }
                    (Some(t), _) => Typing::Declared(t),
                    (None, ColumnType::List(item)) => {
                        Typing::of_list(Some(Typing::Star(Some((**item).clone()))))
                    }
                    (None, t) => Typing::Star(Some(t.clone())),
                };
                (self.column_name(j), Some(typing))
            })
            .collect();
        if self.header_has_levels() {
            return nest_projectors(columns);
        }
        columns
            .into_iter()
            .map(|(name, typing)| Value::typed_projection(1, name, typing))
            .collect()
    }

    /// `| fields`: the columns as bare projectors, by ordinal on the
    /// array face, nested by level as `header` nests them.
    pub fn field_projectors(&self) -> Vec<Value> {
        // (a list column's projector takes the list sigil, `:@marks`)
        let columns: Vec<(String, Option<Typing>)> = (0..self.width())
            .map(|j| {
                let list = (self.list_column(j) == Some(true)).then(|| Typing::of_list(None));
                (self.column_name(j), list)
            })
            .collect();
        if self.header_has_levels() {
            return nest_projectors(columns);
        }
        columns
            .into_iter()
            .map(|(name, typing)| Value::typed_projection(1, name, typing))
            .collect()
    }

    /// A matrix from rows of one width: every cell coerced TOGETHER
    /// to the least type all of them admit, by the column lattice,
    /// so the array is of one type (spec: Tables and Reshapes,
    /// transpose). The rows are expected of one width.
    pub fn matrix(rows: Vec<Vec<Value>>) -> Table {
        let w = rows.first().map_or(0, Vec::len);
        let cells: Vec<Value> = rows.into_iter().flatten().collect();
        let (_, coerced) = type_column(cells);
        let rows: Vec<Vec<Value>> = if w == 0 {
            Vec::new()
        } else {
            coerced.chunks(w).map(|c| c.to_vec()).collect()
        };
        Table::assemble(None, rows, Vec::new(), 0, None)
    }

    /// The column types, one per column: the type of the cells as
    /// stored (text for a column of nulls).
    pub fn types(&self) -> Vec<ColumnType> {
        (0..self.width())
            .map(|j| {
                // a declared column answers its declaration (a tuple
                // column's cells are lists, which no cell types)
                if let Some(ty) = self.declaration(j) {
                    return ty;
                }
                match self
                    .rows()
                    .map(|r| r.get(j))
                    .find(|c| !matches!(c, Value::Null))
                {
                    // a list column: its items are of one type, the
                    // first that is not null in any cell (text where
                    // every list is empty)
                    Some(Value::List(_)) => ColumnType::List(std::sync::Arc::new(
                        self.rows()
                            .find_map(|r| match r.get(j) {
                                Value::List(items) => items.iter().find_map(ColumnType::of),
                                _ => None,
                            })
                            .unwrap_or(ColumnType::Text),
                    )),
                    Some(cell) => ColumnType::of(&cell).unwrap_or(ColumnType::Text),
                    None => ColumnType::Text,
                }
            })
            .collect()
    }

    /// Whether a cell of the table may hold a list: a column
    /// declared as a list or a tuple, or one stored as values, the
    /// only storage a list fits. The cheap test before a column's
    /// kind is asked ([`Table::list_column`]): most tables hold
    /// none, and their rows are read with no word of this.
    pub fn holds_structures(&self) -> bool {
        self.declared
            .iter()
            .any(|d| matches!(d, Some(ColumnType::Tuple(_) | ColumnType::List(_))))
            || self.columns.iter().any(|c| matches!(c, Column::Mixed(_)))
    }

    /// Whether the column at `j` is a LIST column (spec: The Table,
    /// "List columns"): declared one, or undeclared with a list in
    /// its first cell that is not null. `None` where the column has
    /// no value in any row, which answers either read. Read off the
    /// column's storage: a typed column holds single values, and
    /// only one stored as values is looked into.
    pub fn list_column(&self, j: usize) -> Option<bool> {
        if let Some(ty) = self.declaration(j) {
            return Some(matches!(ty, ColumnType::List(_)));
        }
        let col = self.columns.get(j)?;
        match col {
            Column::Null(_) => None,
            Column::Mixed(cells) => cells
                .iter()
                .find(|c| !matches!(c, Value::Null))
                .map(|c| matches!(c, Value::List(_))),
            Column::Bool { nulls, .. }
            | Column::Int { nulls, .. }
            | Column::Float { nulls, .. }
            | Column::Text { nulls, .. } => (nulls.count < col.len()).then_some(false),
        }
    }

    /// `| types`: the column types as a list of words.
    pub fn types_value(&self) -> Value {
        Value::list(
            self.types()
                .into_iter()
                .map(|t| Value::Str(t.word().to_string()))
                .collect(),
        )
    }

    /// Whether every cell holds a scalar or null — what a table
    /// promises (spec: The Table).
    pub fn is_flat(&self) -> bool {
        self.rows().flat_map(|r| r.iter()).all(|c| {
            !matches!(
                c,
                Value::List(_) | Value::Record(_) | Value::Table(_) | Value::Foreign(_)
            )
        })
    }

    /// The rows as the list of records a frame stands for (positional
    /// lists on the array face).
    pub fn into_records(self) -> Value {
        Value::list(
            (0..self.n)
                .map(|i| {
                    let r = self.row_cells(i);
                    match &self.header {
                        Some(h) => Value::Record(h.iter().cloned().zip(r).collect()),
                        None => Value::list(r),
                    }
                })
                .collect(),
        )
    }

    /// The number of columns: the header's width, else the first
    /// row's (every row is padded or refused to that width).
    pub fn width(&self) -> usize {
        match &self.header {
            Some(h) => h.len(),
            None => self.columns.len(),
        }
    }

    /// `@(rows; columns)`.
    pub fn shape(&self) -> Value {
        Value::list(vec![
            Value::Int(self.n_rows() as i64),
            Value::Int(self.width() as i64),
        ])
    }

    /// The kind, for messages: `a table 3×2`, `a matrix 2×2`, `a
    /// headerless table 2×2` ([`Table::kind_name`]).
    pub fn kind(&self) -> String {
        format!("{} {}", self.kind_name(), self.dims())
    }

    /// The rows and the columns, as a message writes them: `3×2`.
    pub fn dims(&self) -> String {
        format!("{}×{}", self.n_rows(), self.width())
    }

    /// The table's name in a message, by the owner's ruling of
    /// 2026-11-10: "a table" where it has a header, the typical form;
    /// "a matrix" where it has none and its columns are all numeric,
    /// integer or float in any mix, or all of one other type; "a
    /// headerless table" for any other without a header, whose
    /// columns are typed each on its own. ("I would retire 'frame'";
    /// "array" is retired for a table too, and stays a JSON array's
    /// and a library's word. The messages said "a frame 3×2" and "an
    /// array 2×2" until 0.80: the review of 2026-12-17,
    /// commands-stdlib T2.)
    pub fn kind_name(&self) -> &'static str {
        if self.header.is_some() {
            return "a table";
        }
        let types = self.types();
        let numeric = |t: &ColumnType| matches!(t, ColumnType::Integer | ColumnType::Float);
        let one_type = match types.split_first() {
            Some((first, rest)) => types.iter().all(numeric) || rest.iter().all(|t| t == first),
            None => false,
        };
        if one_type {
            "a matrix"
        } else {
            "a headerless table"
        }
    }

    /// Whether the table is a sample: one column and no header, the
    /// reading a list of values admits, which reads back to it.
    pub fn is_sample(&self) -> bool {
        self.header.is_none() && self.width() == 1
    }

    /// The row reading: a frame's rows as records, an array's as
    /// lists, a sample's as its values.
    pub fn rows_value(&self) -> Value {
        Value::list(self.rows().map(|r| self.row_value(&r.cells())).collect())
    }

    fn row_value(&self, row: &[Value]) -> Value {
        match &self.header {
            Some(h) if self.header_has_levels() => {
                nest_by_levels(h.iter().cloned().zip(row.iter().cloned()).collect())
            }
            Some(h) => Value::Record(h.iter().cloned().zip(row.iter().cloned()).collect()),
            None if self.width() == 1 => row.first().cloned().unwrap_or(Value::Null),
            None => Value::list(row.to_vec()),
        }
    }

    /// The row at `i` (1-based), as the row reading gives it.
    pub fn row(&self, i: usize) -> Option<Value> {
        (i >= 1)
            .then(|| self.row_at(i - 1))
            .flatten()
            .map(|r| self.row_value(&r.cells()))
    }

    /// The column reading: a record of lists, keyed by the header,
    /// or by ordinal (`1`, `2`, …) on the array face; on an indexed
    /// table a record of records, each column keyed by the labels
    /// (the index column itself left out).
    pub fn columns_value(&self) -> Value {
        if self.index > 0 || self.header_has_levels() {
            let fields: Vec<(String, Value)> = (self.index..self.width())
                .map(|j| {
                    let name = self.column_name(j);
                    let v = self
                        .column_value(&name)
                        .unwrap_or_else(|_| self.column_at(j));
                    (name, v)
                })
                .collect();
            // an indexed table's columns keyed by its names: nested
            // by level only where the names are paths
            return if self.levels {
                nest_by_levels(fields)
            } else {
                Value::record(fields)
            };
        }
        let cols: Vec<Value> = (0..self.width()).map(|j| self.column_at(j)).collect();
        let keys: Vec<String> = match &self.header {
            Some(h) => h.clone(),
            None => (1..=self.width()).map(|j| j.to_string()).collect(),
        };
        Value::Record(keys.into_iter().zip(cols).collect())
    }

    /// The header as a list of names; null on the array face. Under
    /// a header with levels the outer names, each once in the order
    /// first met, as the keys of the nested record `| %` gives.
    pub fn header_value(&self) -> Value {
        match &self.header {
            Some(h) if self.header_has_levels() => {
                let mut outer: Vec<&str> = Vec::new();
                for name in h {
                    let o = name.split_once(':').map_or(name.as_str(), |(o, _)| o);
                    if !outer.contains(&o) {
                        outer.push(o);
                    }
                }
                Value::list(
                    outer
                        .into_iter()
                        .map(|o| Value::Str(o.to_string()))
                        .collect(),
                )
            }
            Some(h) => Value::list(h.iter().cloned().map(Value::Str).collect()),
            None => Value::Null,
        }
    }

    /// The rows `a..b` (1-based, inclusive, either end open) as a
    /// table under the same header.
    pub fn slice(&self, a: Option<i64>, b: Option<i64>) -> Table {
        let n = self.n as i64;
        let from = a.unwrap_or(1).clamp(1, n + 1) - 1;
        let to = b.unwrap_or(n).clamp(0, n);
        let (from, to) = if from < to {
            (from as usize, to as usize)
        } else {
            (0, 0)
        };
        Table {
            header: self.header.clone(),
            columns: self.columns.iter().map(|c| c.slice(from, to)).collect(),
            n: to - from,
            declared: self.declared.clone(),
            index: self.index,
            name: self.name.clone(),
            levels: self.levels,
        }
    }

    /// The output form: the literal with the header and each row on
    /// a line of its own, so it pastes back as the constructor.
    pub fn to_quarb_lines(&self) -> String {
        let mut parts: Vec<String> = Vec::with_capacity(self.n_rows() + 1);
        if let Some(h) = &self.header {
            parts.push(format!("@({})", self.header_spellings(h).join("; ")));
        }
        // a headerless table is the matrix: its rows print as lists
        // (spec: Table Construction, draft 166); a frame's as records
        let sigil = if self.header.is_some() { '%' } else { '@' };
        for r in self.rows() {
            let cells: Vec<String> = r.iter().map(|v| v.to_quarb()).collect();
            parts.push(format!("{sigil}({})", cells.join("; ")));
        }
        if parts.len() <= 1 {
            return format!("#({})", parts.join(""));
        }
        format!("#({})", parts.join(";\n  "))
    }

    fn column_at(&self, j: usize) -> Value {
        Value::list(self.rows().map(|r| r.get(j)).collect())
    }

    /// The kinds of the columns by name, for the reads of a row
    /// (spec: The Table, "List columns"): `Some(true)` a list
    /// column, `Some(false)` a column of single values, `None` a
    /// column with no value in any row, which answers either read.
    pub fn column_kinds(&self) -> Vec<(String, Option<bool>)> {
        (0..self.width())
            .map(|j| (self.column_name(j), self.list_column(j)))
            .collect()
    }

    /// Where the column named `name` stands (0-based): the header's
    /// name on a frame, else the ordinal, as [`Table::column`] reads.
    pub fn column_position(&self, name: &str) -> Option<usize> {
        let ordinal = || {
            name.parse::<usize>()
                .ok()
                .filter(|&j| j >= 1 && j <= self.width())
                .map(|j| j - 1)
        };
        match &self.header {
            Some(h) => h.iter().position(|c| c == name).or_else(ordinal),
            None => ordinal(),
        }
    }

    /// A column by name, as a list: the header's name on a frame, the
    /// ordinal's text (`"2"`) on the array face, where the ordinals
    /// are the column names.
    pub fn column(&self, name: &str) -> Option<Value> {
        match &self.header {
            // By name first; a number that names no column is the
            // ordinal (`#*:2`, the second column; spec: Context
            // Accessors).
            Some(h) => h
                .iter()
                .position(|c| c == name)
                .or_else(|| {
                    name.parse::<usize>()
                        .ok()
                        .filter(|&j| j >= 1 && j <= self.width())
                        .map(|j| j - 1)
                })
                .map(|j| self.column_at(j)),
            None => name
                .parse::<usize>()
                .ok()
                .filter(|j| *j >= 1 && *j <= self.width())
                .map(|j| self.column_at(j - 1)),
        }
    }

    /// The rows and columns exchanged: an array's transpose.
    pub fn transposed(&self) -> Table {
        let w = self.width();
        Table::new(
            None,
            (0..w)
                .map(|j| self.rows().map(|r| r.get(j)).collect())
                .collect(),
        )
    }

    /// The header's names as the literal writes them: a column
    /// under levels as its path, any other name as a key.
    fn header_spellings(&self, h: &[String]) -> Vec<String> {
        h.iter()
            .enumerate()
            .map(|(j, k)| header_spelling(k, self.levels && j >= self.index))
            .collect()
    }

    /// The literal that reads back: `#(@(name; age); %("Braund";
    /// 22))` for a frame, `#(%(1; 2); %(3; 4))` for an array: every row a
    /// record, the header the one list.
    pub fn to_quarb(&self) -> String {
        self.quarb_form(false)
    }

    /// [`to_quarb`](Self::to_quarb), and under `stored` a cell that
    /// is a node reference as the text of its locator
    /// ([`Value::to_quarb_stored`]).
    fn quarb_form(&self, stored: bool) -> String {
        let mut parts: Vec<String> = Vec::with_capacity(self.n_rows() + 1);
        if let Some(h) = &self.header {
            parts.push(format!("@({})", self.header_spellings(h).join("; ")));
        }
        let sigil = if self.header.is_some() { '%' } else { '@' };
        for r in self.rows() {
            let cells: Vec<String> = r.iter().map(|v| v.quarb_form(stored)).collect();
            parts.push(format!("{sigil}({})", cells.join("; ")));
        }
        format!("#({})", parts.join("; "))
    }
}

/// What a command library implements for the values it keeps in
/// its own form; see [`Value::Foreign`].
pub trait Foreign: Send + Sync {
    /// The kind, for messages: `DataFrame 17×3`, `ndarray (17, 3)
    /// float64`.
    fn kind(&self) -> String;
    /// The object's own text (its display).
    fn display(&self) -> String;
    /// The row reading (`| @`): a frame as a list of records with
    /// its index as the first field, an array as nested lists, a
    /// series as a list. `Err` names why there is none.
    fn rows(&self) -> Result<Value, String>;
    /// The column reading (`| %`): a frame as a record of columns,
    /// each a record keyed by the index; a series on a named index
    /// as one record. `Err` names why there is none (an array has
    /// no names).
    fn columns(&self) -> Result<Value, String>;
    /// The object itself, for the library that made it.
    fn as_any(&self) -> &dyn std::any::Any;
}

/// A shared library value; equal to another only as the same object.
#[derive(Clone)]
pub struct ForeignValue(pub std::sync::Arc<dyn Foreign>);

impl ForeignValue {
    pub fn new(f: impl Foreign + 'static) -> ForeignValue {
        ForeignValue(std::sync::Arc::new(f))
    }

    /// The refusal for a command that has no reading of a library
    /// value, naming the kind and the two exports.
    pub fn refusal(&self, command: &str) -> String {
        format!(
            "{command}: {} is a library value; '| @' exports its rows, '| %' its columns",
            self.0.kind()
        )
    }
}

impl std::ops::Deref for ForeignValue {
    type Target = dyn Foreign;
    fn deref(&self) -> &Self::Target {
        &*self.0
    }
}

impl PartialEq for ForeignValue {
    fn eq(&self, other: &ForeignValue) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for ForeignValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Foreign({})", self.0.kind())
    }
}

impl Value {
    /// A record of text keys from its fields.
    pub fn record(fields: Vec<(String, Value)>) -> Value {
        Value::Record(Record::new(fields))
    }

    /// A projector: the ladder (1 `:`, 2 `::`, 3 `:::`) and
    /// its key.
    pub fn projection(ladder: u8, key: impl Into<String>) -> Value {
        Value::Projection {
            ladder,
            key: key.into(),
            typing: None,
        }
    }

    /// A projector with its trait brackets (spec: Projectors, draft
    /// 166): `:A<int>` declares, `:A<*; float>` reports.
    pub fn typed_projection(ladder: u8, key: impl Into<String>, typing: Option<Typing>) -> Value {
        Value::Projection {
            ladder,
            key: key.into(),
            typing,
        }
    }

    /// A typed projector's declared type: `Some` under `<int>`,
    /// `None` on a bare projector, under the star, and on every
    /// other value.
    pub fn declared_type(&self) -> Option<ColumnType> {
        match self {
            Value::Projection {
                typing: Some(t), ..
            } => t.declared(),
            _ => None,
        }
    }

    /// A quarq from its body (spec: Quarqs): the source is the
    /// body's canonical spelling in `q(…)`; `projector` is the
    /// structure of projectors the body folds to, if it is one.
    pub fn quarq(body: Vec<crate::syntax::ast::Command>, projector: Option<Value>) -> Value {
        let source = crate::syntax::unparse::quarq_source(&body);
        Value::Quarq(Quarq {
            source,
            body: std::sync::Arc::new(body),
            projector: projector.map(Box::new),
            holes: std::sync::Arc::new(Vec::new()),
            form: None,
            at: None,
        })
    }

    /// A quarq standing for one construct exactly (design paper: the
    /// node overwrite, the constructors): its body the commands the
    /// construct reads as after a pipe, its form the construct.
    pub fn quarq_form(form: crate::syntax::expand::Form) -> Value {
        let body = form.as_commands();
        // a construct with no reading after a pipe (a trait block)
        // prints as itself
        let source = if body.is_empty() {
            format!("q({})", form.text())
        } else {
            crate::syntax::unparse::quarq_source(&body)
        };
        Value::Quarq(Quarq {
            source,
            body: std::sync::Arc::new(body),
            projector: None,
            holes: std::sync::Arc::new(Vec::new()),
            form: Some(Box::new(form)),
            at: None,
        })
    }

    /// A quarq template: a body with expansions still to fill.
    pub fn quarq_template(
        body: Vec<crate::syntax::ast::Command>,
        holes: Vec<crate::syntax::ast::Hole>,
    ) -> Value {
        let source = crate::syntax::unparse::quarq_source(&body);
        Value::Quarq(Quarq {
            source,
            body: std::sync::Arc::new(body),
            projector: None,
            holes: std::sync::Arc::new(holes),
            form: None,
            at: None,
        })
    }

    /// Whether a projector stands in the value, at any depth of
    /// lists, records and tables: what the glued colon and the
    /// commands that take a held projector read on their topic.
    pub fn holds_projector(&self) -> bool {
        match self {
            Value::Projection { .. } => true,
            Value::List(items) => items.iter().any(Value::holds_projector),
            Value::Record(fields) => fields.iter().any(|(_, v)| v.holds_projector()),
            Value::Table(t) => t.rows().flat_map(|r| r.iter()).any(|v| v.holds_projector()),
            _ => false,
        }
    }

    /// A projector's spelling, as the projection is written:
    /// the colons and the key, quoted where it is no identifier.
    pub fn projector_spelling(ladder: u8, key: &str, typing: Option<&Typing>) -> String {
        let mut s = Value::projection_spelling(ladder, key);
        // a list column's projector: the list sigil before the name
        if typing.is_some_and(Typing::is_list) {
            let colons = s.len() - s.trim_start_matches(':').len();
            s.insert(colons, '@');
        }
        if let Some(t) = typing {
            s.push_str(&t.spelling());
        }
        s
    }

    pub fn projection_spelling(ladder: u8, key: &str) -> String {
        // an identifier or a position (`:1`, `::0`) stands bare. A
        // key that holds a colon is quoted, the one name it is
        // (`:'bar:A'`): a header with levels answers its columns
        // nested by level (`:bar:@(:A)`, ruling 2026-11-10), so a
        // path spelled bare (`:bar:A`, which no position read back
        // as this key) is no projector's spelling.
        let bare = {
            let mut cs = key.chars();
            (matches!(cs.next(), Some(c) if c.is_alphabetic() || c == '_')
                && cs.all(|c| c.is_alphanumeric() || c == '_' || c == '-'))
                || (!key.is_empty() && key.bytes().all(|b| b.is_ascii_digit()))
        };
        let key = if bare {
            key.to_string()
        } else {
            format!("'{}'", key.replace('\\', "\\\\").replace('\'', "\\'"))
        };
        format!("{}{key}", ":".repeat(usize::from(ladder.clamp(1, 3))))
    }

    /// A list value from its elements.
    pub fn list(items: Vec<Value>) -> Value {
        Value::List(std::sync::Arc::new(items))
    }

    /// A table value (shared like a list).
    pub fn table(t: Table) -> Value {
        Value::Table(std::sync::Arc::new(t))
    }

    /// The elements of a list value, taken out of their sharing
    /// (cloned only when another holder remains).
    pub fn into_items(self) -> Option<Vec<Value>> {
        match self {
            Value::List(l) => Some(std::sync::Arc::try_unwrap(l).unwrap_or_else(|a| (*a).clone())),
            _ => None,
        }
    }

    /// A byte count as a typed quantity on the information base —
    /// the mint for every adapter's `size` fact, so `[:::size >
    /// 1GiB]`, `| convert(MB)`, and typed size totals work
    /// uniformly. (Exact up to 2^53 bytes — 8 PiB — beyond which
    /// f64 granularity coarsens; no substrate this engine mounts
    /// reports single objects there.)
    pub fn bytes(n: i64) -> Value {
        // On the information base, the bit (B = 8 b); written as
        // the byte count it is, so a size prints `65 B` and reads
        // beside `200 kB` on one scale.
        Value::Quantity {
            value: n as f64 * 8.0,
            base: "b".to_string(),
            written: Some((n as f64, "B".into())),
            glued: false,
        }
    }

    /// A bytes value of `octets` (spec: Bytes). ([`Value::bytes`] is
    /// older and another thing: a size, the quantity in `B`.)
    pub fn bin(octets: impl Into<std::sync::Arc<[u8]>>) -> Value {
        Value::Bytes(octets.into())
    }

    /// The octets a command defined on octets takes (spec: Bytes,
    /// "Each takes a bytes value as it takes the bytes of a text"):
    /// a bytes value's own, a text's UTF-8. `None` for any other
    /// kind.
    pub fn octets(&self) -> Option<&[u8]> {
        match self {
            Value::Bytes(b) => Some(b),
            Value::Str(s) => Some(s.as_bytes()),
            _ => None,
        }
    }

    /// Whether the value is a file record whose content is bytes and
    /// that names no encoding: `%(path = …; content = [bin …])`.
    fn is_file_record_of_bytes(&self) -> bool {
        match self {
            Value::Record(r) => {
                matches!(r.get("content"), Some(Value::Bytes(_)))
                    && matches!(r.get("path"), Some(Value::Str(_)))
                    && r.get("encoding").is_none()
            }
            _ => false,
        }
    }

    /// Truthiness, for predicate coercion: `Null`, `false`, `0`, the
    /// empty string, the empty bytes value, and the empty list and
    /// record are falsy; everything else is truthy.
    pub fn is_truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Int(n) => *n != 0,
            Value::Float(f) => *f != 0.0,
            Value::Str(s) => !s.is_empty(),
            Value::Bytes(b) => !b.is_empty(),
            Value::List(l) => !l.is_empty(),
            Value::Record(o) => !o.is_empty(),
            Value::Table(t) => t.n_rows() != 0,
            Value::Instant { .. } => true,
            Value::Period { .. } => true,
            Value::Quantity { value, .. } => *value != 0.0,
            // No truth value: a predicate on a library value is
            // refused by kind, and false.
            Value::Foreign(f) => {
                crate::value::ambient::record_refusal(f.refusal("a predicate"));
                false
            }
            // A reference names a node: true.
            Value::Node(_) => true,
            Value::Projection { .. } => true,
            Value::Quarq(_) => true,
        }
    }

    /// The *temporal reading* (spec: The Temporal Fragment): the UTC
    /// timeline point a value denotes, if any — an instant itself,
    /// an integer or float read as epoch seconds, or ISO-8601 text.
    /// Booleans, lists, records, durations, and non-ISO text have
    /// none.
    pub fn temporal_reading(&self) -> Option<(i64, u32)> {
        match self {
            Value::Instant { secs, nanos, .. } => Some((*secs, *nanos)),
            // A period reads as its first instant.
            Value::Period { start, .. } => Some((*start, 0)),
            Value::Int(n) => Some(epoch_split_int(*n)),
            Value::Float(f) if f.is_finite() => Some(epoch_split(*f)),
            Value::Str(s) => crate::temporal::parse_iso(s).map(|(s, n, _)| (s, n)),
            _ => None,
        }
    }

    /// The temporal reading with the offset it is written in: the
    /// timeline point, and `None` for an instant written with no
    /// offset, `Some(0)` for `Z`, `Some(m)` for `±hh:mm`. A number is
    /// an epoch, a point of the timeline, and so `Z` (ruling
    /// 2026-11-10); a period reads as its first instant, written
    /// with none.
    pub fn offset_reading(&self) -> Option<(i64, u32, Option<i16>)> {
        match self {
            Value::Instant {
                secs,
                nanos,
                offset_min,
                ..
            } => Some((*secs, *nanos, *offset_min)),
            Value::Period { start, .. } => Some((*start, 0, None)),
            Value::Int(n) => {
                let (s, n) = epoch_split_int(*n);
                Some((s, n, Some(0)))
            }
            Value::Float(f) if f.is_finite() => {
                let (s, n) = epoch_split(*f);
                Some((s, n, Some(0)))
            }
            Value::Str(s) => crate::temporal::parse_iso(s),
            _ => None,
        }
    }

    /// The seconds of the wall clock an instant is written on: the
    /// timeline's, moved by the written offset. The components of an
    /// instant are read here (ruling 2026-11-10: in the written
    /// offset, no longer in UTC); with no offset the two agree.
    pub fn wall_secs(secs: i64, offset_min: Option<i16>) -> i64 {
        secs.saturating_add(i64::from(offset_min.unwrap_or(0)) * 60)
    }

    /// An instant from a number since the epoch under the one epoch
    /// rule (ruling 2026-11-08): seconds, or milliseconds from 10^11
    /// up — what `datetime`, the `<instant>` cast and the `_at`/`_on`
    /// suffixes all read. An epoch is a point of the timeline, so the
    /// instant is `Z` (ruling 2026-11-10: an instant written with no
    /// offset is the one an offset can be declared on, and an epoch
    /// is none of those).
    pub fn from_epoch(x: f64) -> Value {
        let (secs, nanos) = epoch_split(x);
        Value::Instant {
            secs,
            nanos,
            offset_min: Some(0),
            calendar: Default::default(),
        }
    }

    /// [`Value::from_epoch`] of an integer, split in integers.
    pub fn from_epoch_int(n: i64) -> Value {
        let (secs, nanos) = epoch_split_int(n);
        Value::Instant {
            secs,
            nanos,
            offset_min: Some(0),
            calendar: Default::default(),
        }
    }

    /// The instant a number written as text stands for since the
    /// epoch: an integer form in integers, any other finite number
    /// as a double; `None` for text that is no number.
    pub fn from_epoch_text(s: &str) -> Option<Value> {
        let t = s.trim();
        if let Ok(n) = t.parse::<i64>() {
            return Some(Value::from_epoch_int(n));
        }
        t.parse::<f64>()
            .ok()
            .filter(|f| f.is_finite())
            .map(Value::from_epoch)
    }

    /// The *calendar reading* (spec: The Calendar Reading): the
    /// period a value denotes, if any — a period itself, ISO-8601
    /// text at reduced precision (or a full instant's text), an
    /// integer (that year), or an instant at the grain it prints
    /// at (the day for a midnight instant with no offset, the
    /// second otherwise).
    pub fn calendar_reading(&self) -> Option<crate::period::Period> {
        use crate::period::Period;
        match self {
            Value::Period {
                start,
                grain,
                calendar,
            } => Some(Period {
                start: *start,
                grain: *grain,
                calendar: *calendar,
            }),
            // an integer is epoch seconds wherever an instant is
            // expected and leaves the calendar coercion; the year
            // is written with its trailing dash, `2025-`
            Value::Int(_) => None,
            Value::Instant {
                secs,
                nanos,
                offset_min,
                calendar,
            } => Some(Period::of_instant(*secs, *nanos, *offset_min).in_calendar(*calendar)),
            Value::Str(s) => year_word(s).or_else(|| Period::parse(s)).or_else(|| {
                crate::temporal::parse_iso(s)
                    .map(|(secs, nanos, off)| Period::of_instant(secs, nanos, off))
            }),
            _ => None,
        }
    }

    /// When a declared date says (the user, 2026-11-16: "Try not to
    /// return null for ::published if you have data. Why not just
    /// return the calendar period"): the instant of a full ISO date
    /// or timestamp, and the calendar period of an ISO date at
    /// reduced precision, a year (`1776`) or a year and month
    /// (`1776-02`), which prints as it is written. What `::published`
    /// and `::modified` answer in every format. Wording that is no
    /// ISO date ("17 February 1776") says none.
    pub fn declared_when(text: &str) -> Option<Value> {
        let text = text.trim();
        if let Some((secs, nanos, offset_min)) = crate::temporal::parse_iso(text) {
            return Some(Value::Instant {
                secs,
                nanos,
                offset_min,
                calendar: Default::default(),
            });
        }
        // a year, or a year and a month: digits, one dash at most
        let (year, month) = text.split_once('-').unwrap_or((text, ""));
        let digits = |s: &str, n: std::ops::RangeInclusive<usize>| {
            n.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
        };
        let shaped = digits(year, 4..=6)
            && (digits(month, 2..=2) || (month.is_empty() && !text.contains('-')));
        if !shaped {
            return None;
        }
        Value::Str(text.to_string())
            .calendar_reading()
            .map(Value::period)
    }

    /// A period as a value.
    pub fn period(p: crate::period::Period) -> Value {
        Value::Period {
            start: p.start,
            grain: p.grain,
            calendar: p.calendar,
        }
    }

    /// The *unital reading* (spec: The Unital Reading): the
    /// dimensioned magnitude a value denotes, if any — a quantity
    /// itself, or unit text (`5km`, `0.2 kW`) scaled through the
    /// frozen built-in table. Bare numbers read as the *partner's*
    /// base at the comparison site (they carry no dimension of
    /// their own), so they are not read here.
    pub fn unital_reading(&self) -> Option<(f64, String)> {
        match self {
            Value::Quantity { value, base, .. } => Some((*value, base.clone())),
            Value::Str(s) => crate::value::quantity::parse_unit_text(s)
                .map(|(v, base, ..)| (v, base.to_string())),
            _ => None,
        }
    }

    /// The *durational reading* (spec: The Durational Reading): the
    /// span a value denotes, if any — a duration itself, a number
    /// read as seconds, or span text (an ISO-8601 duration or a
    /// systemd time-span like `5d3h5min`). Booleans, lists, records,
    /// instants, and other text have none.
    pub fn durational_reading(&self) -> Option<(i64, u32)> {
        match self {
            Value::Quantity { .. } => self.span_parts(),
            // A bare number is not seconds: time is a dimension like
            // the others (spec: the durational coercion, draft 155).
            // Unit text in a time unit first (`2h` keeps its written
            // unit), then ISO-8601 and the multi-component span text
            Value::Str(s) => crate::value::quantity::parse_unit_text(s)
                .filter(|(_, base, ..)| base == "s")
                .map(|(v, ..)| split_seconds(v))
                .or_else(|| crate::temporal::parse_span(s)),
            _ => None,
        }
    }

    /// A span of time: the quantity of dimension T on the base `s`
    /// (spec: Duration), seconds and nanoseconds in, displayed in
    /// seconds unless a written unit is set.
    pub fn seconds(secs: i64, nanos: u32) -> Value {
        Value::Quantity {
            value: secs as f64 + nanos as f64 / 1e9,
            base: "s".to_string(),
            written: None,
            glued: false,
        }
    }

    /// Whether the value is a quantity of time.
    pub fn is_duration(&self) -> bool {
        matches!(self, Value::Quantity { base, .. } if base == "s")
    }

    /// The seconds and nanoseconds of a time quantity.
    pub fn span_parts(&self) -> Option<(i64, u32)> {
        match self {
            Value::Quantity { value, base, .. } if base == "s" && value.is_finite() => {
                Some(split_seconds(*value))
            }
            _ => None,
        }
    }

    /// The Quarb form: the value spelled as Quarb
    /// query text, so a printed result reads back as an expression.
    /// Strings quoted as literals, numbers and booleans bare,
    /// `null`, lists as `@(a; b)`, records as `%(k = v; k2 = v2)`
    /// with bare identifier keys; instants, durations, and
    /// quantities in their written form. This is what `qua` prints
    /// for a record or list result — JSON is `| json` / `--json`.
    pub fn to_quarb(&self) -> String {
        self.quarb_form(false)
    }

    /// The Quarb form of a value that is kept and read back later, a
    /// session's stored result: [`to_quarb`](Self::to_quarb), with a
    /// node reference at any depth as the text of its locator (spec:
    /// Node references, "It prints as the node's locator ... and it
    /// serializes as that text"). The printed form writes the locator
    /// bare, and read as a query that is a path: it runs, against
    /// whatever is mounted when it is read.
    pub fn to_quarb_stored(&self) -> String {
        self.quarb_form(true)
    }

    fn quarb_form(&self, stored: bool) -> String {
        match self {
            Value::Null => "null".to_string(),
            Value::Node(n) if stored => quarb_string(&n.locator),
            Value::Str(s) => quarb_string(s),
            Value::List(l) => {
                // Two or more records of one shape (the same keys in
                // the same order) print as the record array, the
                // header once; records that differ in shape print
                // record by record, so no sparse grid is shown.
                if let Some(keys) = record_array_keys(l) {
                    let mut parts: Vec<String> = Vec::with_capacity(l.len() + 1);
                    let names: Vec<String> = keys.iter().map(|(k, _)| quarb_key(k)).collect();
                    parts.push(format!("@({})", names.join("; ")));
                    for item in l.iter() {
                        if let Value::Record(o) = item {
                            let cells: Vec<String> =
                                o.iter().map(|(_, v)| v.quarb_form(stored)).collect();
                            parts.push(format!("%({})", cells.join("; ")));
                        }
                    }
                    return format!("@%({})", parts.join("; "));
                }
                let inner: Vec<String> = l.iter().map(|v| v.quarb_form(stored)).collect();
                format!("@({})", inner.join("; "))
            }
            Value::Record(o) => {
                let inner: Vec<String> = o
                    .iter()
                    .enumerate()
                    .map(|(i, (_, v))| format!("{} = {}", o.key_quarb(i), v.quarb_form(stored)))
                    .collect();
                format!("%({})", inner.join("; "))
            }
            Value::Table(t) => t.quarb_form(stored),
            // A library value has no Quarb form that reads back; its
            // text is the object's own display.
            Value::Projection {
                ladder,
                key,
                typing,
            } => Value::projector_spelling(*ladder, key, typing.as_ref()),
            Value::Quarq(q) => q.source.clone(),
            other => other.to_string(),
        }
    }

    /// A table a boundary would make implicitly — a library's frame
    /// or two-dimensional array, an adapter's tabular source — as the
    /// engine's value: the table when it is flat, else the list of
    /// records that keeps its shape (spec: The Table). One rule for
    /// every boundary; the explicit constructors (`#(…)`, `| #`)
    /// refuse instead, since the query asked for a table.
    /// The one rule for an implicit table (spec: The Table, the flat
    /// table): flat rows are the table, typed by `Table::new`; rows
    /// with a structured cell (a frame's object column of lists)
    /// keep their shape as a list of records. The flatness is read
    /// off the raw rows: `Table::new` would coerce the lists to text.
    pub fn table_or_records(header: Option<Vec<String>>, rows: Vec<Vec<Value>>) -> Value {
        Value::indexed_table_or_records(header, rows, 0)
    }

    /// [`Value::table_or_records`] of rows whose first `index` columns
    /// are the labels of the rows: a frame's own index, which arrives
    /// as the table's (the user's ruling of 2026-12-02). Rows that
    /// keep their shape as records have no index to keep.
    pub fn indexed_table_or_records(
        header: Option<Vec<String>>,
        rows: Vec<Vec<Value>>,
        index: usize,
    ) -> Value {
        let raw = Table::assemble(header, rows, Vec::new(), index, None);
        if raw.is_flat() {
            Value::table(
                raw.retyped()
                    .unwrap_or_else(|_| unreachable!("no column is declared")),
            )
        } else {
            raw.into_records()
        }
    }

    /// What a result line shows: a scalar bare (text unquoted), a
    /// record or list in its Quarb form.
    pub fn display_form(&self) -> String {
        match self {
            // a bare null prints as `null` (spec: the default print,
            // draft 166): an empty line is the empty text's, and what
            // a query shows reads back as what it says
            Value::Null => "null".to_string(),
            Value::List(_) | Value::Record(_) => self.to_quarb(),
            Value::Projection {
                ladder,
                key,
                typing,
            } => Value::projector_spelling(*ladder, key, typing.as_ref()),
            Value::Quarq(q) => q.source.clone(),
            Value::Table(t) => t.to_quarb_lines(),
            other => other.to_string(),
        }
    }

    /// Strict-JSON rendering: strings quoted and escaped, numbers and
    /// booleans bare, null literal, lists as arrays, records as
    /// key-ordered JSON objects. This is the `| json` / `| jsonl`
    /// serialization and the `--json` / `--jsonl` output.
    pub fn to_json(&self) -> String {
        match self {
            Value::Null => "null".to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Int(n) => n.to_string(),
            Value::Float(f) if f.is_finite() => format_float(*f),
            // JSON has no spelling for infinity or NaN.
            Value::Float(_) => "null".to_string(),
            Value::Str(s) => json_string(s),
            // base64, the interchange form of bytes (spec: Bytes)
            Value::Bytes(b) => json_string(&crate::value::encoding::base64(b)),
            Value::List(l) => {
                let inner: Vec<String> = l.iter().map(Value::to_json).collect();
                format!("[{}]", inner.join(", "))
            }
            Value::Record(o) => {
                let mut inner: Vec<String> = o
                    .iter()
                    .map(|(k, v)| format!("{}: {}", json_string(k), v.to_json()))
                    .collect();
                // A file record whose content is bytes says beside it
                // how the content is written here (spec: File
                // records): what reads the JSON back has a text and
                // the word that it is base64.
                if self.is_file_record_of_bytes() {
                    inner.push("\"encoding\": \"base64\"".to_string());
                }
                format!("{{{}}}", inner.join(", "))
            }
            Value::Instant { .. } | Value::Period { .. } | Value::Quantity { .. } => {
                json_string(&self.to_string())
            }
            // The row reading, serialized.
            Value::Table(t) => t.rows_value().to_json(),
            // The row reading, serialized; its text where the object
            // has no rows.
            Value::Foreign(f) => match f.rows() {
                Ok(rows) => rows.to_json(),
                Err(_) => json_string(&f.display()),
            },
            // The locator text: no JSON form keeps nodeness.
            Value::Node(n) => json_string(&n.locator),
            Value::Projection {
                ladder,
                key,
                typing,
            } => json_string(&Value::projector_spelling(*ladder, key, typing.as_ref())),
            // The source text: no JSON form keeps a quarq.
            Value::Quarq(q) => json_string(&q.source),
        }
    }

    /// The key under which a value may be indexed for equality
    /// (`=`, the value match `=>`): two values with keys compare
    /// equal only if their keys are equal — the numeric reading
    /// when there is one (so `1`, `1.0` and `"1"` share a key, as
    /// they compare equal), else the text, booleans and null apart.
    /// The key is necessary, not sufficient: two integers a double
    /// cannot tell apart share one, and every candidate is still
    /// tested. `None` for values compared under another reading
    /// (instants, durations, quantities, lists, records, and text
    /// that reads as a quantity, `"1 km"`, which equals `"1000 m"`):
    /// a search for one, or among them, takes the scan.
    pub fn equality_key(&self) -> Option<String> {
        match self {
            Value::Int(_) | Value::Float(_) | Value::Str(_) => {
                // The number as the comparison reads a mixed pair,
                // by magnitude: a double's bits, -0.0 as 0. (An
                // integer keyed as itself and a float as its text,
                // so 9007199254740993 and the float …992.0, equal
                // under `=`, missed each other.)
                if let Some(n) = self.numeric_reading().and_then(|n| n.numeric()) {
                    let n = if n == 0.0 { 0.0 } else { n };
                    return Some(format!("n:{:x}", n.to_bits()));
                }
                // unit text compares by magnitude in its dimension,
                // and an ISO-8601 duration or span text as the span
                // it writes (`"PT1H"` equals `"60min"`)
                if let Value::Str(s) = self {
                    let unit = crate::value::quantity::scale_in_run;
                    if crate::value::quantity::parse_unit_text_with(s, &unit).is_some()
                        || crate::temporal::parse_span(s).is_some()
                    {
                        return None;
                    }
                }
                Some(format!("s:{self}"))
            }
            Value::Bool(b) => Some(format!("b:{b}")),
            Value::Null => Some("0:".to_string()),
            Value::Node(n) => Some(format!("node:{}", n.id)),
            // A projection compares as its bare key's text and a quarq
            // as its source (`stdlib::compare`), so each is keyed as
            // that text is. (A projection was keyed `s:KEY` whatever
            // the key read as, and a quarq under a prefix of its own:
            // `:1` and 1, a quarq and the text of its source, equal
            // under `=`, were keyed apart, and a search by the key
            // missed the pair.)
            Value::Projection { key, .. } => Value::Str(key.clone()).equality_key(),
            Value::Quarq(q) => Value::Str(q.source.clone()).equality_key(),
            _ => None,
        }
    }

    /// The numeric value, for numeric comparison and aggregation.
    /// `Int` and `Float` coerce, and so does a string that parses as a
    /// finite number\,---\,without which numeric work would silently
    /// fail over text adapters, where every value is a string (an HTML
    /// attribute like `rank="3"`, a CSV cell). Non-numeric strings,
    /// booleans, lists, and null do not coerce.
    pub fn numeric(&self) -> Option<f64> {
        match self {
            Value::Int(n) => Some(*n as f64),
            Value::Float(f) => Some(*f),
            Value::Str(s) => {
                crate::value::number::read(s, crate::value::number::Decimal::Canonical)
                    .and_then(|v| v.numeric())
            }
            // A quantity's base magnitude, so aggregates work
            // (`::power @| sum` sums watts). Arithmetic never sees
            // this: the quantital fragment intercepts first.
            Value::Quantity { value, .. } => Some(*value),
            _ => None,
        }
    }

    /// The *numeric reading* (spec: The Numeric Fragment) — like
    /// [`Value::numeric`], but type-preserving: text with integer
    /// form reads as an exact `Int`, so arithmetic over text-sourced
    /// values stays exact. At most one reading exists; booleans,
    /// lists, and null have none.
    pub fn numeric_reading(&self) -> Option<Value> {
        match self {
            Value::Int(n) => Some(Value::Int(*n)),
            Value::Float(f) => Some(Value::Float(*f)),
            // The canonical form, the underscore its one group
            // separator (`1_234`). A source that writes its numbers
            // otherwise declares it (`?decimal=`), and its text
            // arrives in the canonical form. (Until 0.76.0 the comma
            // and the space grouped here by default: `1,234`.)
            Value::Str(s) => {
                crate::value::number::read(s, crate::value::number::Decimal::Canonical)
            }
            // a quantity of dimension one (a percent, an angle) reads
            // as the number it is, its base magnitude (ruling
            // 2026-11-09); a dimensioned quantity has no numeric
            // reading — the quantital fragment reads it
            Value::Quantity { value, base, .. } if base == "1" => Some(Value::Float(*value)),
            _ => None,
        }
    }

    /// A total order for sorting — transitive by construction, via
    /// a per-value canonical key (see [`SortKey`]): null, then
    /// booleans, then the *magnitude lines* (numbers and instants
    /// as epoch seconds on the dimensionless line, durations as
    /// seconds on the line of `T`, quantities on their dimension's
    /// line by base magnitude, and text through its one reading —
    /// the text readings are disjoint by grammar), then readingless
    /// text, then bytes, then lists item by item and records field
    /// by field, each item by this same order. Values meeting
    /// on one line compare by magnitude alone, so `PT1M` and `60_s`
    /// are equal, `1_km` and `1000_m` too; `60` is on another line
    /// (spec: Relations, draft 155), so `group` and `unique` keep
    /// "£30" and "30" apart.
    ///
    /// Ordering contexts with an adapter at hand should call
    /// [`Value::compare_with`] so mounted custom units read; this
    /// wrapper uses the frozen built-in table.
    pub fn compare(&self, other: &Value) -> std::cmp::Ordering {
        self.compare_with(other, &crate::value::quantity::scale_expr)
    }

    /// [`Value::compare`] with an explicit unit-expression resolver
    /// (the adapter's `unit_scale`), so custom-unit text takes its
    /// place on the magnitude line exactly as it does in criteria.
    pub fn compare_with(
        &self,
        other: &Value,
        scale: &dyn Fn(&str) -> Option<(f64, String)>,
    ) -> std::cmp::Ordering {
        sort_key(self, scale).cmp_key(&sort_key(other, scale))
    }

    /// The value's sort key under an explicit unit resolver — the
    /// hashable form of [`Value::compare_with`]'s equality, for the
    /// aggregates that partition by key.
    pub(crate) fn sort_key_with(&self, scale: &dyn Fn(&str) -> Option<(f64, String)>) -> SortKey {
        note_key(self);
        sort_key(self, scale)
    }

    /// The first two of `values` that are one key to a fold, by
    /// their places: the equality `@|{.k}` partitions by, under the
    /// built-in units. `None` where every value is a key of its own.
    /// (A plan that grouped by its database's own equality is the
    /// scan's only where no two of the keys it gave back meet here.)
    pub fn first_keys_that_meet<'a>(
        values: impl IntoIterator<Item = &'a Value>,
    ) -> Option<(usize, usize)> {
        let mut seen: std::collections::HashMap<SortKey, usize> = std::collections::HashMap::new();
        for (at, value) in values.into_iter().enumerate() {
            let key = sort_key(value, &crate::value::quantity::scale_expr);
            if let Some(&first) = seen.get(&key) {
                return Some((first, at));
            }
            seen.insert(key, at);
        }
        None
    }
}

/// The canonical sort key behind [`Value::compare`]: every value
/// maps to exactly one class, so the order is total and transitive
/// where the old pairwise fragment activation was not (`10 < "1z" <
/// "9" < 10` cycled through the string fallback).
///
/// Equality and hashing agree with `cmp_key` exactly (a magnitude
/// hashes by its bit pattern, which is `total_cmp` equality), so
/// a `HashMap` keyed on sort keys partitions the same way the
/// pairwise comparison does — `group` and `unique_by` look a key
/// up in one probe instead of scanning every group formed so far.
#[derive(Debug, Clone)]
pub(crate) enum SortKey {
    Null,
    Bool(bool),
    /// The magnitude lines, one per dimension: everything with a
    /// numeric, temporal, durational, or unital reading, by its
    /// dimension (`""` for numbers and instants, `T` for durations
    /// and spans, the unit's dimension for a quantity; spec:
    /// Relations) and then by the reading's magnitude — and, where
    /// the magnitude is a whole number, the integer itself, so two
    /// 64-bit integers a double cannot tell apart still order and
    /// key exactly. Lines of different dimensions never meet: a
    /// quantity is equal, and ordered, only to one of its own
    /// dimension, and never to a bare number.
    Line(f64, i64, String),
    /// A period: by its start, the coarser first where two start
    /// together.
    Period(i64, u8),
    /// A text read as a version under `--as=version`, in semver's
    /// precedence ([`Version`]).
    Version(Version),
    /// Text, by codepoint order.
    Text(String),
    /// Bytes, by their octets.
    Bytes(std::sync::Arc<[u8]>),
    /// A list, after the scalars: item by item, each item by its own
    /// key, as a tuple orders, a list before any it begins (spec:
    /// Lists, "a list or a record is keyed item by item"; The Table,
    /// "List columns": "orders and tells its cells apart item by
    /// item, as a tuple does").
    ///
    /// (A structure was keyed by its printed text. Two lists that
    /// `=` calls equal were two keys wherever their texts differ,
    /// `@(1)` and `@(1.0)`, `@(1_km)` and `@(1000_m)`, an instant at
    /// two offsets; lists of numbers ordered as texts, 100 before 9;
    /// `--as=KIND` reached no item; and two structures that hold
    /// different bytes of one length were one key, the placeholder
    /// naming the length alone. The review of 2026-12-17, values W1
    /// and B6.)
    List(Vec<SortKey>),
    /// A value with no parts to key by, after the lists: a node
    /// reference by its place and its node, a table by its literal,
    /// a library value by its identity. By the text made for each.
    Opaque(String),
    /// A record, last: field by field in the order written, each by
    /// its name and then its value's key (two records of the same
    /// fields in another order are two values to `=` and two keys).
    Record(Vec<(String, SortKey)>),
}

impl PartialEq for SortKey {
    fn eq(&self, other: &SortKey) -> bool {
        self.cmp_key(other) == std::cmp::Ordering::Equal
    }
}

impl Eq for SortKey {}

impl std::hash::Hash for SortKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.rank().hash(state);
        match self {
            SortKey::Null => {}
            SortKey::Bool(b) => b.hash(state),
            SortKey::Line(f, i, dim) => {
                dim.hash(state);
                // -0.0 and 0.0 are one point of the line, and every
                // NaN one: `cmp_key` calls two NaNs equal whatever
                // their bits (`0 div 0` mints the negative one), so
                // they hash alike (ruling 2026-11-10: two NaNs dedup
                // under `unique` and group together; `=` between
                // them stays false).
                let point = if f.is_nan() {
                    f64::NAN
                } else if *f == 0.0 {
                    0.0
                } else {
                    *f
                };
                point.to_bits().hash(state);
                i.hash(state);
            }
            SortKey::Period(start, grain) => {
                start.hash(state);
                grain.hash(state);
            }
            SortKey::Version(v) => v.hash(state),
            SortKey::Text(s) | SortKey::Opaque(s) => s.hash(state),
            SortKey::Bytes(b) => b.hash(state),
            SortKey::List(items) => {
                items.len().hash(state);
                for item in items {
                    item.hash(state);
                }
            }
            SortKey::Record(fields) => {
                fields.len().hash(state);
                for (name, key) in fields {
                    name.hash(state);
                    key.hash(state);
                }
            }
        }
    }
}

impl SortKey {
    /// A point of the dimensionless line from a double: a whole
    /// number in range carries its integer, anything else zero.
    fn line(f: f64) -> SortKey {
        SortKey::line_of(f, String::new())
    }

    /// A point of the line of dimension `dim`.
    fn line_of(f: f64, dim: String) -> SortKey {
        let whole = f.fract() == 0.0 && f.abs() < 9.2e18;
        SortKey::Line(f, if whole { f as i64 } else { 0 }, dim)
    }

    fn rank(&self) -> u8 {
        match self {
            SortKey::Null => 0,
            SortKey::Bool(_) => 1,
            SortKey::Line(..) => 2,
            SortKey::Period(..) => 3,
            SortKey::Version(_) => 4,
            SortKey::Text(_) => 5,
            SortKey::Bytes(_) => 6,
            SortKey::List(_) => 7,
            SortKey::Opaque(_) => 8,
            SortKey::Record(_) => 9,
        }
    }

    pub(crate) fn cmp_key(&self, other: &SortKey) -> std::cmp::Ordering {
        use SortKey::*;
        match (self, other) {
            (Bool(a), Bool(b)) => a.cmp(b),
            // NaN (mintable by query arithmetic) orders after every
            // other number, whichever sign bit it carries (`0 div 0`
            // mints a negative NaN, which `total_cmp` alone would
            // put before -inf); two NaNs are equal.
            // The dimensionless line first, then the dimensions in
            // text order; magnitudes meet only within one line.
            (Line(a, i, da), Line(b, j, db)) => {
                let magnitude = || match (a.is_nan(), b.is_nan()) {
                    (true, true) => i.cmp(j),
                    (true, false) => std::cmp::Ordering::Greater,
                    (false, true) => std::cmp::Ordering::Less,
                    (false, false) => {
                        if *a == 0.0 && *b == 0.0 {
                            i.cmp(j)
                        } else {
                            a.total_cmp(b).then(i.cmp(j))
                        }
                    }
                };
                // A ratio and a bare number order in the base, as
                // `<` orders them (ruling 2026-11-09: `5_% < 0.5`):
                // the number line and dimension one meet by
                // magnitude, the line breaking a tie, so the two
                // stay unequal. (Dimension one stood after every
                // number: `@(0.5; 5_%) | sort` left 5_% last.)
                //
                // The two lines that meet stand before every other
                // line, whatever its name. (Every other pair of
                // lines was ordered by the dimensions' text, and a
                // dimension whose name stands before `1` there, `$/M`
                // of a price, put the price below a ratio by name,
                // the ratio below a number by magnitude and the
                // number below the price by name: `@(5; 3_%; 2_$/kg)`
                // sorted three ways by the order it was given in,
                // where the order is total. The review of
                // 2026-12-17, values B14.)
                let meet = |d: &str| d.is_empty() || d == "1";
                match (meet(da), meet(db)) {
                    (true, true) => magnitude().then_with(|| da.cmp(db)),
                    (true, false) => std::cmp::Ordering::Less,
                    (false, true) => std::cmp::Ordering::Greater,
                    (false, false) => da.cmp(db).then_with(magnitude),
                }
            }
            (Period(a, g), Period(b, h)) => a.cmp(b).then(g.cmp(h)),
            (Version(a), Version(b)) => a.cmp(b),
            (Bytes(a), Bytes(b)) => a.cmp(b),
            (Text(a), Text(b)) | (Opaque(a), Opaque(b)) => a.cmp(b),
            (List(a), List(b)) => a
                .iter()
                .zip(b)
                .map(|(x, y)| x.cmp_key(y))
                .find(|o| o.is_ne())
                .unwrap_or_else(|| a.len().cmp(&b.len())),
            (Record(a), Record(b)) => a
                .iter()
                .zip(b)
                .map(|((m, x), (n, y))| m.cmp(n).then_with(|| x.cmp_key(y)))
                .find(|o| o.is_ne())
                .unwrap_or_else(|| a.len().cmp(&b.len())),
            _ => self.rank().cmp(&other.rank()),
        }
    }
}

/// How a keyed command reads the texts among its keys before it
/// compares them: its option `--as=KIND` (spec: the keyed commands;
/// the user's ruling of 2026-11-29, relayed by lang: "commands like
/// sort etc should have a option for interpreting strings, e.g.
/// --as=instant --as=version and --as=auto, but without it it should
/// not interpret them, and compare as they are"). The option changes
/// how values are compared and never the values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyReading {
    /// Every text as the number it writes.
    Number,
    /// Every text as the instant it writes.
    Instant,
    /// Every text as a version, in semver's precedence ([`Version`]).
    Version,
    /// Every text as the number, the quantity, the span or the
    /// instant it writes: the reading every key had before the
    /// ruling.
    Auto,
    /// Every value by its text, a number among them.
    Text,
}

impl KeyReading {
    /// The reading `--as=KIND` names, or `None` for a word that is
    /// no kind.
    pub(crate) fn named(kind: &str) -> Option<KeyReading> {
        Some(match kind {
            "number" => KeyReading::Number,
            "instant" => KeyReading::Instant,
            "version" => KeyReading::Version,
            "auto" => KeyReading::Auto,
            "text" => KeyReading::Text,
            _ => return None,
        })
    }
}

thread_local! {
    /// The reading the keyed command at work asked for; none, and a
    /// text is a text.
    static KEY_READING: std::cell::Cell<Option<KeyReading>> =
        const { std::cell::Cell::new(None) };
}

/// Run `f`, the work of one keyed command, with the texts among its
/// keys read as `reading` says. The reading is the command's alone:
/// what stood before it stands again when `f` ends.
pub(crate) fn with_key_reading<T>(reading: Option<KeyReading>, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<KeyReading>);
    impl Drop for Restore {
        fn drop(&mut self) {
            KEY_READING.set(self.0);
        }
    }
    let _restore = Restore(KEY_READING.replace(reading));
    f()
}

/// What the keys of the command at work were, for its one warning
/// (NUMBERS_AS_TEXT; the user's ruling of 2026-11-29, relayed by
/// lang: "agreed"): a command that ORDERS tells whenever it ordered,
/// as texts, values that write numbers; a command that only TELLS
/// APART tells where the text reading changed its answer, two texts
/// that write one number (`"2"`, `"2.0"`) or a text beside the
/// number it writes, and nowhere else (a `unique` over years or ids
/// answers what numbers would).
///
/// Either tells only where such texts are the bulk of what the
/// command read (the user's ruling of 2026-11-29, relayed by lang:
/// "C, agreed"): more than half of the texts it read write a number,
/// a quantity or a span. A stream of words that holds a few numerals
/// is a stream of words, and nothing is said of it; a column of
/// measurements is told. The texts alone are counted, each as often
/// as the command read it: a null, a number, an instant and a node
/// are on neither side.
#[derive(Default)]
pub(crate) struct KeysMet {
    /// The texts the command read, and those among them that write
    /// a number, a quantity or a span.
    read: u64,
    writing: u64,
    /// Every text judged, by its hash: a text met again is not read
    /// again.
    seen: std::collections::HashSet<u64>,
    /// The texts that write a number, a quantity or a span, each
    /// once, by their hash.
    texts: std::collections::HashSet<u64>,
    /// What those texts wrote.
    wrote: Wrote,
    /// The first two of them.
    first: Vec<String>,
    /// The first number among the keys.
    number: Option<String>,
    /// What wrote each value met, by the value in its base unit and
    /// what it is of: a text (its hash) or a number (`None`), with
    /// the value as it prints.
    by_number: std::collections::HashMap<u64, (Option<u64>, Value)>,
    /// The writings that met another writing of their number, each
    /// once however often its key is built, and the first such pair.
    met_again: std::collections::HashSet<(u64, Option<u64>)>,
    first_again: Option<(String, String)>,
    /// What the writings that met another wrote.
    wrote_again: Wrote,
}

impl KeysMet {
    /// Whether the texts that write a number, a quantity or a span
    /// are the bulk of the texts read: more than half, exactly half
    /// being none.
    fn bulk(&self) -> bool {
        2 * self.writing > self.read
    }

    /// For a command that orders: the count and the first pair where
    /// values that write numbers were ordered as the texts they are,
    /// two such texts or one beside a number.
    pub(crate) fn ordered(self) -> Option<(usize, String, String, Wrote)> {
        if !self.bulk() {
            return None;
        }
        let count = self.texts.len();
        let wrote = self.wrote;
        let mut first = self.first.into_iter();
        match (first.next(), first.next(), self.number) {
            (Some(a), Some(b), _) => Some((count, a, b, wrote)),
            (Some(a), None, Some(n)) => Some((count, a, n, wrote)),
            _ => None,
        }
    }

    /// For a command that tells apart: the count and the first pair
    /// of values that write one number and were kept apart as texts.
    pub(crate) fn told_apart(self) -> Option<(usize, String, String, Wrote)> {
        if !self.bulk() {
            return None;
        }
        let count = self.met_again.len();
        let wrote = self.wrote_again;
        self.first_again.map(|(a, b)| (count, a, b, wrote))
    }
}

/// What a text writes that a typed read would read: a number, a span
/// of time, or a quantity of some dimension (its base expansion).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Written {
    Number,
    Span,
    Quantity(String),
}

/// What the texts one command or comparison met wrote, for the
/// warning's words and the type it points at: nothing yet, one kind,
/// or several.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Wrote {
    #[default]
    Nothing,
    Numbers,
    Quantities,
    Spans,
    Several,
}

impl Wrote {
    /// With one more text, which wrote `kind`.
    pub(crate) fn with(self, kind: &Written) -> Wrote {
        let one = match kind {
            Written::Number => Wrote::Numbers,
            Written::Span => Wrote::Spans,
            Written::Quantity(_) => Wrote::Quantities,
        };
        match self {
            Wrote::Nothing => one,
            same if same == one => same,
            _ => Wrote::Several,
        }
    }

    /// With what another tally met.
    pub(crate) fn and(self, other: Wrote) -> Wrote {
        match (self, other) {
            (Wrote::Nothing, w) | (w, Wrote::Nothing) => w,
            (a, b) if a == b => a,
            _ => Wrote::Several,
        }
    }
}

/// What a text could write, by its look alone: no reader is called.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    /// A numeral and nothing after it, `42`, `-1.5`, `3e8`.
    Number,
    /// A numeral and a unit's letters, `42 kW`, `90min`, `1h30min`.
    Unit,
    /// An ISO 8601 span, `PT12H`.
    IsoSpan,
    /// Nothing a typed read would read as a number, a quantity or
    /// a span: a name, a date, a time, a version, an identifier.
    No,
}

/// The shape of a text, one pass over its bytes (the tally of
/// NUMBERS_AS_TEXT looks before it reads: a reader called on every
/// text that begins with a digit made an order between two columns
/// of identifiers four times slower, pin 52). A date, a time and a
/// version stop at their first `-`, `:` or second `.`; an identifier
/// such as `0003a1f9` at the digit that follows its letters.
pub(crate) fn shape(s: &str) -> Shape {
    let b = s.as_bytes();
    let mut i = 0;
    match b.first() {
        None => return Shape::No,
        Some(b'P') => {
            // `P` then digits or `T`: `P2D`, `PT12H`
            return match b.get(1) {
                Some(c) if c.is_ascii_digit() || *c == b'T' => Shape::IsoSpan,
                _ => Shape::No,
            };
        }
        Some(b'+' | b'-') => i = 1,
        _ => {}
    }
    let digits = |from: usize| b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let whole = digits(i);
    i += whole;
    let mut fraction = 0;
    if b.get(i) == Some(&b'.') {
        fraction = digits(i + 1);
        // a point that closes the numeral is the numeral's (`2.`
        // reads as 2: the look let it pass for no number, and the
        // manual's own `+1 1. 2 2.` was no longer told, pin 53's
        // content before any pin had it)
        if fraction > 0 || (whole > 0 && i + 1 == b.len()) {
            i += 1 + fraction;
        }
    }
    if whole + fraction == 0 {
        return Shape::No;
    }
    // an exponent, where digits follow it
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(b.get(i + 1), Some(b'+' | b'-')));
        let exponent = digits(i + 1 + sign);
        if exponent > 0 {
            i += 1 + sign + exponent;
        }
    }
    if i == b.len() {
        return Shape::Number;
    }
    // one space or the underscore, then a unit: a letter of any
    // script or a sign a unit is written with
    if matches!(b[i], b' ' | b'_') {
        i += 1;
    }
    let starts = |c: u8| c.is_ascii_alphabetic() || c >= 0x80 || matches!(c, b'%' | b'$');
    if !b.get(i).copied().is_some_and(starts) {
        return Shape::No;
    }
    // letters, then at most digits that close the text or stand in
    // a compound (`m2`, `m^2`, `km/h`, `1h30min`): a digit followed
    // by a letter with no operator between is a span's next part
    // only where the letters before it were a span's unit, which
    // the reader settles; an identifier's run of mixed digits and
    // letters past the first two parts is none
    let mut parts = 0;
    let mut in_digits = false;
    for &c in &b[i..] {
        match c {
            c if c.is_ascii_digit() => {
                if !in_digits {
                    parts += 1;
                    in_digits = true;
                }
            }
            b'-' | b':' | b',' | b'.' | b'@' | b'#' | b'=' | b'(' | b')' | b'[' | b']' => {
                return Shape::No;
            }
            _ => in_digits = false,
        }
    }
    if parts > 3 {
        return Shape::No;
    }
    Shape::Unit
}

/// The value a text of a known [`shape`] writes, in its base unit,
/// and what it is of: a number, a span, a quantity. `None` for a
/// text that writes none. A reader is called only on a text whose
/// shape says it could write one.
pub(crate) fn written_as(s: &str, shape: Shape) -> Option<(f64, Written)> {
    match shape {
        Shape::No => None,
        Shape::Number => crate::value::number::read(s, crate::value::number::Decimal::Canonical)
            .and_then(|n| n.numeric())
            .map(|n| (n, Written::Number)),
        Shape::Unit => {
            if let Some((value, base, ..)) = crate::value::quantity::parse_unit_text(s) {
                return Some(match base.as_str() {
                    "s" => (value, Written::Span),
                    _ => (value, Written::Quantity(base)),
                });
            }
            crate::temporal::parse_span(s)
                .map(|(secs, nanos)| (secs as f64 + nanos as f64 / 1e9, Written::Span))
        }
        Shape::IsoSpan => crate::temporal::parse_span(s)
            .map(|(secs, nanos)| (secs as f64 + nanos as f64 / 1e9, Written::Span)),
    }
}

thread_local! {
    /// The keys the command at work has built, while one listens.
    static KEYS_MET: std::cell::RefCell<Option<KeysMet>> = const { std::cell::RefCell::new(None) };
}

/// Run `f`, the work of one command, and say what its keys were. A
/// command inside it listens for itself, and what it met is its own.
pub(crate) fn listening_to_keys<T>(f: impl FnOnce() -> T) -> (T, KeysMet) {
    let outer = KEYS_MET.replace(Some(KeysMet::default()));
    let out = f();
    let met = KEYS_MET.replace(outer).unwrap_or_default();
    (out, met)
}

/// A key is built for `v` (once a value: [`Value::sort_key_with`]).
/// Under a reading the command asked for, nothing is noted: the
/// command said how its texts are read.
fn note_key(v: &Value) {
    if KEY_READING.get().is_some() {
        return;
    }
    KEYS_MET.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(met) = slot.as_mut() else { return };
        use std::hash::{Hash, Hasher};
        // the value a key writes (a number, a quantity, a span; the
        // quantities and the spans since the widening of 2026-11-29:
        // `sort_by(::draw)` over "6.4 kW" and "10 kW" is the same
        // trap), and the text's hash where a text writes it
        let (number, kind, text) = match v {
            Value::Str(s) => {
                // every text read counts, as often as it is read
                met.read += 1;
                // a text that could write nothing is not hashed
                let looks = shape(s);
                if looks == Shape::No {
                    return;
                }
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                s.hash(&mut hasher);
                let hash = hasher.finish();
                // a text met before was judged then
                if !met.seen.insert(hash) {
                    if met.texts.contains(&hash) {
                        met.writing += 1;
                    }
                    return;
                }
                let Some((n, kind)) = written_as(s, looks) else {
                    return;
                };
                met.writing += 1;
                (n, kind, Some(hash))
            }
            Value::Int(n) => (*n as f64, Written::Number, None),
            Value::Float(f) => (*f, Written::Number, None),
            _ => return,
        };
        match text {
            Some(hash) => {
                if met.texts.insert(hash) {
                    met.wrote = met.wrote.with(&kind);
                    if met.first.len() < 2 {
                        met.first.push(v.to_quarb());
                    }
                }
            }
            None if met.number.is_none() => met.number = Some(v.to_quarb()),
            None => {}
        }
        // one slot a value and what it is of: `5` and "5 km" are
        // not two writings of one value
        let point = if number == 0.0 { 0.0f64 } else { number };
        let slot = {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            point.to_bits().hash(&mut hasher);
            kind.hash(&mut hasher);
            hasher.finish()
        };
        match met.by_number.get(&slot) {
            // (the value is kept as it is and printed only where a
            // second writing meets it: it was printed for every
            // distinct key, and a `top` or a sort over a column of
            // numbers made a string a number to no purpose; the
            // release candidate's timings, 2026-11-30)
            None => {
                met.by_number.insert(slot, (text, v.clone()));
            }
            // the same writing again: one value to a text's key too
            Some((first, _)) if *first == text => {}
            Some((_, shown)) => {
                let shown = shown.to_quarb();
                if met.met_again.insert((slot, text)) {
                    met.wrote_again = met.wrote_again.with(&kind);
                    if met.first_again.is_none() {
                        met.first_again = Some((shown, v.to_quarb()));
                    }
                }
            }
        }
    });
}

/// The key of a text. A text is a text, whatever it writes (spec:
/// Relations, "the commands that need one class for each value ...
/// take a text as a text"): `"10"` stands before `"9"`, and `"2"`,
/// `"2.0"` and `"02"` are three values. (A text that wrote a number,
/// a quantity, a span or an instant took that value's place on its
/// line, so the look of a text decided its class.) Under a reading
/// the command asked for, a text that reads as the kind takes the
/// kind's place, and one that does not stays a text, in its own
/// class.
fn text_key(
    s: &str,
    reading: Option<KeyReading>,
    scale: &dyn Fn(&str) -> Option<(f64, String)>,
) -> SortKey {
    let number = || {
        crate::value::number::read(s, crate::value::number::Decimal::Canonical)
            .and_then(|v| v.numeric())
            .map(SortKey::line)
    };
    let instant = || {
        crate::temporal::parse_iso(s)
            .map(|(secs, nanos, _)| SortKey::line(secs as f64 + nanos as f64 / 1e9))
    };
    let read = match reading {
        None | Some(KeyReading::Text) => None,
        Some(KeyReading::Number) => number(),
        Some(KeyReading::Instant) => instant(),
        Some(KeyReading::Version) => Version::read(s).map(SortKey::Version),
        // (a text has at most one of the readings: numeric text
        // carries no unit, unit text excludes pure time, span text
        // needs its span grammar, ISO text is none of those)
        Some(KeyReading::Auto) => number()
            .or_else(|| {
                crate::value::quantity::parse_unit_text_with(s, scale).map(|(bv, base, ..)| {
                    SortKey::line_of(bv, crate::value::quantity::dimension_of(&base))
                })
            })
            .or_else(|| {
                crate::temporal::parse_span(s).map(|(secs, nanos)| {
                    SortKey::line_of(secs as f64 + nanos as f64 / 1e9, "T".to_string())
                })
            })
            .or_else(instant),
    };
    read.unwrap_or_else(|| SortKey::Text(s.to_string()))
}

/// A version as `--as=version` orders it (the user's ruling of
/// 2026-11-29, relayed by lang: "yes, semver precedence"; spec: the
/// keyed commands). A leading `v` is skipped. The core is the
/// segments between dots: a segment of digits compares as a number,
/// a segment with a letter as text and after a number in the same
/// place, and a shorter core stands before a longer one that begins
/// with it (`1.2` before `1.2.0`). A tag after the first `-` puts
/// the version before its release (`1.0.0-rc1` before `1.0.0`), its
/// own dotted segments compared the same way (`alpha.2` before
/// `alpha.10`). What follows a `+` is not compared. A text with no
/// digit is no version.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Version {
    core: Vec<Segment>,
    tag: Tag,
}

/// One dotted segment: a number before a word, by the order of the
/// two variants.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Segment {
    Number(u128),
    Word(String),
}

/// A pre-release before its release, by the order of the two
/// variants.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Tag {
    Pre(Vec<Segment>),
    Release,
}

impl Version {
    fn read(text: &str) -> Option<Version> {
        if !text.contains(|c: char| c.is_ascii_digit()) {
            return None;
        }
        let text = text.strip_prefix('v').unwrap_or(text);
        let compared = text.split_once('+').map_or(text, |(before, _)| before);
        let segments = |part: &str| -> Vec<Segment> {
            part.split('.')
                .map(|segment| {
                    match segment.bytes().all(|b| b.is_ascii_digit()) && !segment.is_empty() {
                        true => segment
                            .parse()
                            .map(Segment::Number)
                            .unwrap_or_else(|_| Segment::Word(segment.to_string())),
                        false => Segment::Word(segment.to_string()),
                    }
                })
                .collect()
        };
        Some(match compared.split_once('-') {
            Some((core, tag)) => Version {
                core: segments(core),
                tag: Tag::Pre(segments(tag)),
            },
            None => Version {
                core: segments(compared),
                tag: Tag::Release,
            },
        })
    }
}

fn sort_key(v: &Value, scale: &dyn Fn(&str) -> Option<(f64, String)>) -> SortKey {
    // `--as=text` compares every value by its text, a number among
    // them (a null, a node and a structure keep their own classes)
    if KEY_READING.get() == Some(KeyReading::Text)
        && matches!(
            v,
            Value::Bool(_)
                | Value::Int(_)
                | Value::Float(_)
                | Value::Instant { .. }
                | Value::Period { .. }
                | Value::Quantity { .. }
        )
    {
        return SortKey::Text(v.to_string());
    }
    match v {
        Value::Null => SortKey::Null,
        Value::Bool(b) => SortKey::Bool(*b),
        Value::Int(n) => SortKey::Line(*n as f64, *n, String::new()),
        Value::Float(f) => SortKey::line(*f),
        Value::Instant { secs, nanos, .. } => SortKey::line(*secs as f64 + *nanos as f64 / 1e9),
        Value::Period { start, grain, .. } => SortKey::Period(*start, *grain as u8),
        Value::Quantity { value, base, .. } => {
            SortKey::line_of(*value, crate::value::quantity::dimension_of(base))
        }
        // A library value keys by identity: equal only to itself,
        // ordered after the lists ([`SortKey::Opaque`]).
        Value::Foreign(x) => {
            SortKey::Opaque(format!("\u{0}foreign:{:p}", std::sync::Arc::as_ptr(&x.0)))
        }
        // A node reference keys by its NODE, after the lists
        // (spec: Node references, "two references are equal when
        // they name the same node, whatever path reached it").
        // References ORDER as their nodes stand in the document
        // (`node_key`). (The key was the locator alone, and a
        // reference's text is not always one node's:
        // every row of a CSV is `/row`, same-named siblings of an
        // XML document `/shelf/book`. `unique`, `unique_by` and
        // every command that keys by this comparison merged the
        // references of different nodes, in silence, where `=` and a
        // fold's key told them apart. Lang's finding, 2026-11-26.)
        Value::Node(n) => SortKey::Opaque(node_key(n)),
        // a projection orders and equals as its bare key's text
        Value::Projection { key, .. } => sort_key(&Value::Str(key.clone()), scale),
        // a quarq orders and equals as its source text
        Value::Quarq(q) => sort_key(&Value::Str(q.source.clone()), scale),
        // A table keys by its literal, after the lists.
        Value::Table(t) => SortKey::Opaque(format!("\u{0}table:{}", t.to_quarb())),
        Value::Str(s) => text_key(s, KEY_READING.get(), scale),
        // Bytes are not ordered by `<`; a sort still has to place
        // them, and a key still has to tell two of them apart: a
        // class of their own after the texts, by their octets.
        Value::Bytes(b) => SortKey::Bytes(b.clone()),
        // a structure by its items, each by this same rule: a text
        // among them is a text, a number a number, bytes their
        // octets, a reference its node, and the reading a keyed
        // command asked for reaches them
        Value::List(items) => SortKey::List(items.iter().map(|i| sort_key(i, scale)).collect()),
        Value::Record(fields) => SortKey::Record(
            fields
                .iter()
                .map(|(name, field)| (name.clone(), sort_key(field, scale)))
                .collect(),
        ),
    }
}

/// The key text of a node reference: where its node stands in the
/// document, then the node.
///
/// "Nodes in document order" (spec: Lists): the place is the
/// ordinals from the root down, each written at a fixed width, so the
/// text orders as the places do and a node stands before what is
/// under it. (References ordered as their locators READ: twelve items
/// of a JSON array came `/items/1 /items/10 /items/11 /items/12
/// /items/2 …`, and references that print alike, the rows of a CSV,
/// did not order at all. Lang's finding, 2026-11-26.) The node's id
/// closes the key: two references are one key where they name one
/// node, and two nodes that one place cannot tell apart (both in no
/// tree) stay two. Where no run is there to place the node (the
/// calculator, a comparison after the run) the key is the locator and
/// the id, after every node that has a place.
fn node_key(n: &NodeRef) -> String {
    use std::fmt::Write as _;
    let mut key = String::from("\u{0}node:");
    match crate::value::ambient::node_place(n.id) {
        Some(place) => {
            for ordinal in place.iter() {
                let _ = write!(key, "{ordinal:08x}/");
            }
        }
        None => {
            key.push('~');
            key.push_str(&n.locator);
        }
    }
    let _ = write!(key, "\u{0}{:020}", n.id);
    key
}

impl Value {
    /// The first node reference the value holds, at any depth of
    /// lists and records.
    pub fn first_node(&self) -> Option<&NodeRef> {
        match self {
            Value::Node(n) => Some(n),
            Value::List(items) => items.iter().find_map(Value::first_node),
            Value::Record(fields) => fields.iter().find_map(|(_, f)| f.first_node()),
            _ => None,
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Null => Ok(()),
            Value::Bool(b) => write!(f, "{b}"),
            Value::Int(n) => write!(f, "{n}"),
            Value::Float(x) => write!(f, "{}", format_float(*x)),
            Value::Str(s) => write!(f, "{s}"),
            // no textual form: a placeholder that names the length
            Value::Bytes(b) => write!(f, "[bin {}_B]", b.len()),
            Value::Projection { key, .. } => write!(f, "{key}"),
            Value::Quarq(q) => write!(f, "{}", q.source),
            Value::List(items) => {
                let parts: Vec<String> = items.iter().map(|v| v.to_string()).collect();
                write!(f, "{}", parts.join(", "))
            }
            // A record's text is its Quarb form.
            Value::Record(_) => write!(f, "{}", self.to_quarb()),
            Value::Instant {
                secs,
                nanos,
                offset_min,
                ..
            } => write!(
                f,
                "{}",
                crate::temporal::format_instant(*secs, *nanos, *offset_min)
            ),
            Value::Period {
                start,
                grain,
                calendar,
            } => write!(
                f,
                "{}",
                crate::period::Period {
                    start: *start,
                    grain: *grain,
                    calendar: *calendar
                }
                .format()
            ),
            // The written form when the source had one (`42 km`),
            // the base otherwise; single-factor forms re-parse
            // through the unital reading.
            Value::Quantity {
                value,
                base,
                written,
                glued,
            } => match written {
                // a glued literal prints as it was written, the
                // magnitude as a number prints (`1.50kg` is
                // `1.5kg`): it reads back as the value it is
                Some((v, u)) if *glued => write!(f, "{}{}", format_magnitude(*v), u),
                // magnitude, underscore, unit as written (spec: the
                // output form of a quantity), so it pastes back; a
                // Cyrillic designation prints as its SI symbol here,
                // the locale re-spelling it
                Some((v, u)) => write!(
                    f,
                    "{}_{}",
                    format_magnitude(*v),
                    crate::value::quantity::canonical_unit(u)
                ),
                // a span with no written unit prints in the full
                // mixed form, `1h 30min` (spec: Duration)
                None if base == "s" => {
                    write!(
                        f,
                        "{}",
                        crate::value::quantity::duration_text(*value, false)
                    )
                }
                None => write!(f, "{}_{}", format_magnitude(*value), base),
            },
            Value::Foreign(x) => write!(f, "{}", x.display()),
            Value::Table(t) => write!(f, "{}", t.to_quarb()),
            Value::Node(n) => write!(f, "{}", n.locator),
        }
    }
}

/// The base-unit magnitudes of a comparison in which at least one
/// side is a quantity (spec: The Unital Reading), under an explicit
/// unit-expression resolver — the adapter's `unit_scale`, so
/// criterion text may use the mounted document's custom units. The
/// non-quantity side coerces through its unital reading. Dimensions
/// must agree — a base mismatch is no pair, so the comparison fails
/// rather than lies — and a bare number (or numeric text) carries
/// no dimension, so it pairs only with a quantity of dimension `1`
/// (spec: Relations, draft 155: a quantity is equal, and ordered,
/// only to a quantity of its own dimension; `30_km = 30` is false,
/// as is `60_s = 60`, time a dimension like the others).
pub(crate) fn quantital_pair_with(
    a: &Value,
    b: &Value,
    scale: &dyn Fn(&str) -> Option<(f64, String)>,
) -> Option<(f64, f64)> {
    let read = |v: &Value| -> Option<(f64, String, Option<String>)> {
        match v {
            Value::Quantity {
                value,
                base,
                written,
                ..
            } => Some((
                *value,
                base.clone(),
                written.as_ref().map(|(_, u)| u.to_string()),
            )),
            // unit text, else ISO-8601 or span text, a span in seconds
            Value::Str(s) => crate::value::quantity::parse_unit_text_with(s, scale)
                .map(|(bv, b, _, wu)| (bv, b, Some(wu)))
                .or_else(|| {
                    crate::temporal::parse_span(s).map(|(secs, nanos)| {
                        (secs as f64 + nanos as f64 / 1e9, "s".to_string(), None)
                    })
                }),
            _ => None,
        }
    };
    // A bare number is dimensionless: it pairs with a ratio
    // (dimension `1`) and with nothing dimensioned.
    let ratio = |base: &str| crate::value::quantity::dimension_of(base) == "1";
    // (a pair the dimensions decide is said to a comparison that
    // listens, `stdlib::compare::unlike_met`: UNLIKE_DIMENSIONS)
    use crate::stdlib::compare::{BARE, unlike_met};
    match (read(a), read(b)) {
        (Some((va, ba, _)), Some((vb, bb, _))) => {
            if ba == bb {
                Some((va, vb))
            } else {
                unlike_met(|| ba, || bb);
                None
            }
        }
        (Some((va, ba, _)), None) if ratio(&ba) => b.numeric().map(|n| (va, n)),
        (None, Some((vb, bb, _))) if ratio(&bb) => a.numeric().map(|n| (n, vb)),
        // a quantity that has a dimension beside a bare number
        (Some((_, ba, _)), None) => {
            if b.numeric().is_some() {
                unlike_met(|| ba, || BARE.to_string());
            }
            None
        }
        (None, Some((_, bb, _))) => {
            if a.numeric().is_some() {
                unlike_met(|| BARE.to_string(), || bb);
            }
            None
        }
        _ => None,
    }
}

/// Seconds as a float split into whole seconds and nanoseconds, for
/// the bindings that hand a span to a host language.
pub fn split_seconds_pub(f: f64) -> (i64, u32) {
    split_seconds(f)
}

/// Seconds as a float split into whole seconds and nanoseconds.
pub(crate) fn split_seconds(f: f64) -> (i64, u32) {
    let secs = f.floor();
    let nanos = ((f - secs) * 1e9).round();
    if nanos >= 1e9 {
        (secs as i64 + 1, 0)
    } else {
        (secs as i64, nanos as u32)
    }
}

/// `2025-`, the year as a word (spec: Temporal Kinds): digits and a
/// trailing dash, the sign before them for a year before the era.
fn year_word(s: &str) -> Option<crate::period::Period> {
    let body = s.strip_suffix('-')?;
    let (neg, digits) = match body.strip_prefix('-') {
        Some(d) => (true, d),
        None => (false, body),
    };
    if digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let y: i64 = digits.parse().ok()?;
    crate::period::Period::of(
        if neg { -y } else { y },
        1,
        1,
        0,
        0,
        0,
        crate::period::Grain::Year,
    )
}

/// A float as `pretty` draws it (spec: Output Commands, draft 166):
/// at most `precision` digits after the point, trailing zeros
/// dropped, a whole value bare (`-25.1988`, `-1.773333`, `506`);
/// `0` prints the value whole; NaN and the infinities as they are.
/// The value itself is untouched: the output form, `csv` and `json`
/// keep every digit.
pub fn pretty_float(f: f64, precision: usize) -> String {
    if f.is_nan() || f.is_infinite() {
        return format_float(f);
    }
    let fixed = format!("{f:.precision$}");
    match fixed.split_once('.') {
        Some((whole, frac)) => {
            let frac = frac.trim_end_matches('0');
            let whole = if whole == "-0" && frac.is_empty() {
                "0"
            } else {
                whole
            };
            // a whole float keeps its point in every printer (ruling
            // 2026-11-06), the pretty one too
            if frac.is_empty() {
                format!("{whole}.0")
            } else {
                format!("{whole}.{frac}")
            }
        }
        None => fixed,
    }
}

/// A quantity's magnitude or a span's count: the float's text with
/// a whole value's point dropped (`16_km`, `3d`), the value itself
/// being no float.
pub(crate) fn format_magnitude(f: f64) -> String {
    let s = format_float(f);
    match s.strip_suffix(".0") {
        Some(whole) => whole.to_string(),
        None => s,
    }
}

/// A float's text (spec: The Numeric Fragment): the shortest digit
/// string that reads back to the same double, as Python, JavaScript,
/// jq and PostgreSQL print it, in exponent form when the decimal
/// exponent is below -4 or at least 16, exactly Python's repr
/// (`2.89e-82`, `1e-05`, `1.2345678901234568e+29`), positional
/// otherwise (`0.001`, `1234567890123456`); a whole double keeps
/// its point (`3.0`), as every printer does since ruling 2026-11-06,
/// release. NaN and the infinities as Rust spells them.
pub(crate) fn format_float(f: f64) -> String {
    if f.is_nan() {
        return "nan".to_string();
    }
    if f.is_infinite() {
        return if f > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    // a whole float keeps its point (ruling 2026-11-06: `2.0` prints
    // `2.0`, never `2`, so the type survives the round trip)
    let plain = |f: f64| -> String {
        if f.fract() == 0.0 {
            format!("{f:.1}")
        } else {
            f.to_string()
        }
    };
    if f == 0.0 {
        return plain(f);
    }
    let sci = format!("{f:e}");
    let (mantissa, exponent) = sci.split_once('e').expect("an exponent");
    let exponent: i32 = exponent.parse().expect("a decimal exponent");
    if (-4..16).contains(&exponent) {
        return plain(f);
    }
    format!(
        "{mantissa}e{}{:02}",
        if exponent < 0 { '-' } else { '+' },
        exponent.abs()
    )
}

/// JSON-quote a string (the escapes JSON requires; forward slash
/// left alone).
fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

impl From<i64> for Value {
    fn from(n: i64) -> Self {
        Value::Int(n)
    }
}
impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Bool(b)
    }
}
impl From<String> for Value {
    fn from(s: String) -> Self {
        Value::Str(s)
    }
}
impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::Str(s.to_string())
    }
}

#[cfg(test)]
mod tests {
    /// A value is nine words, 72 bytes where a word is eight: the
    /// widest kind's eight and the tag. Every node of a JSON arbor,
    /// every register and every item of a list holds one, so a word
    /// more is a word more everywhere: the flag a quantity gained
    /// for the glued literals (2026-11-29) took a value to ten, and
    /// a JSON fold ran 2% more cycles on 6% more cache misses with
    /// the same instructions (measured 2026-11-30 against 0.74.0).
    /// A new field on a wide kind goes behind a pointer, or an old
    /// one narrows, before this number moves.
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn value_is_nine_words() {
        assert_eq!(std::mem::size_of::<super::Value>(), 72);
    }

    /// Two values that `=` holds for share their equality key where
    /// each has one (the review of 2026-11-23): a projection compares
    /// as its bare key's text and a quarq as its source, and each was
    /// keyed by a rule of its own, apart from the value it equals.
    #[test]
    fn a_projection_and_a_quarq_are_keyed_as_the_text_they_compare_as() {
        use super::Value;
        let projection = |key: &str| Value::Projection {
            ladder: 1,
            key: key.to_string(),
            typing: None,
        };
        for (key, same) in [("1", Value::Int(1)), ("title", Value::Str("title".into()))] {
            let p = projection(key);
            assert!(
                crate::stdlib::compare::compare(&p, crate::syntax::ast::CmpOp::Eq, &same, &|_| {
                    None
                }),
                "{key} = {same}"
            );
            assert_eq!(p.equality_key(), same.equality_key(), "{key} and {same}");
            assert!(p.equality_key().is_some());
        }
        let quarq = Value::quarq(Vec::new(), None);
        let Value::Quarq(q) = &quarq else {
            unreachable!()
        };
        assert_eq!(
            quarq.equality_key(),
            Value::Str(q.source.clone()).equality_key()
        );
    }

    /// What the translators write of a name and of a text, the lexer
    /// reads back as that name and that text (the review of
    /// 2026-11-23: one writer for both, beside the lexer).
    #[test]
    fn a_quoted_name_and_a_quoted_text_read_back() {
        use super::{quote_name, quote_text};
        use crate::syntax::lexer::{Token, lex};
        let texts = [
            "title",
            "first name",
            "it's",
            r#"say "hi""#,
            r#"both ' and ""#,
            r"back\slash",
            "a${b}",
            "n(_1)",
            "dc:title",
            "naïve",
            "",
        ];
        for text in texts {
            let written = quote_name(text);
            let tokens = lex(&format!("/{written}")).unwrap_or_else(|e| panic!("{written}: {e}"));
            assert!(
                matches!(tokens.as_slice(), [_, Token::Name { text: t, .. }] if t == text),
                "the name {text:?} written {written} read {tokens:?}"
            );
            let written = quote_text(text);
            let tokens = lex(&format!("= {written}")).unwrap_or_else(|e| panic!("{written}: {e}"));
            assert!(
                matches!(tokens.as_slice(), [_, Token::Name { text: t, quoted: true, .. }] if t == text),
                "the text {text:?} written {written} read {tokens:?}"
            );
        }
        // a name that lexes bare stays bare, and a text is always quoted
        assert_eq!(quote_name("title"), "title");
        assert_eq!(quote_name("first name"), "'first name'");
        assert_eq!(quote_text("title"), "\"title\"");
        assert_eq!(quote_text(r#"say "hi""#), r#"'say "hi"'"#);
    }

    #[test]
    fn a_key_prints_bare_when_it_reads_bare() {
        use super::quarb_key;
        for k in ["a", "a_b", "in-degree", "x-1", "a-b-c", "x_", "é", ".3"] {
            assert_eq!(quarb_key(k), k, "{k} prints bare");
        }
        for (k, want) in [
            ("e f", r#""e f""#),
            ("a-", r#""a-""#),
            ("a--b", r#""a--b""#),
            ("-a", r#""-a""#),
            ("_x", r#""_x""#),
            ("1a", r#""1a""#),
            ("a.b", r#""a.b""#),
            ("null", r#""null""#),
            ("true", r#""true""#),
            ("nan", r#""nan""#),
            (".and.", r#"".and.""#),
            ("", r#""""#),
        ] {
            assert_eq!(quarb_key(k), want, "{k} prints quoted");
        }
    }

    #[test]
    fn floats_print_as_python_prints_them() {
        for (f, want) in [
            (2.89e-82, "2.89e-82"),
            (0.00001, "1e-05"),
            (1e16, "1e+16"),
            (1.2345678901234568e29, "1.2345678901234568e+29"),
            (0.001, "0.001"),
            (0.0001, "0.0001"),
            (1234567890123456.0, "1234567890123456.0"),
            (3.0, "3.0"),
            (-5e-8, "-5e-08"),
            (0.0, "0.0"),
        ] {
            assert_eq!(format_float(f), want, "{f}");
            assert_eq!(Value::Float(f).to_string(), want);
        }
        assert_eq!(Value::Float(2.89e-82).to_json(), "2.89e-82");
    }

    use super::*;

    /// The hashable sort key partitions exactly as `compare_with`
    /// does: a numeric string, an integer and a float on the same
    /// magnitude share one key (so `group` merges them), text with
    /// no reading stays apart, and a quantity keys by its base
    /// magnitude.
    #[test]
    fn sort_key_hashes_like_it_compares() {
        use std::collections::HashSet;
        let scale = |_: &str| None;
        let keys: HashSet<SortKey> = [
            Value::Str("1".into()),
            Value::Int(1),
            Value::Float(1.0),
            Value::Str("x".into()),
            Value::Str("X".into()),
            Value::Null,
            Value::Bool(true),
        ]
        .iter()
        .map(|v| v.sort_key_with(&scale))
        .collect();
        // a text is a text to the key (ruling 2026-11-29): `"1"` is
        // its own value beside the number 1, which 1.0 is too
        assert_eq!(keys.len(), 6);
        assert_ne!(
            Value::Int(1).sort_key_with(&scale),
            Value::Str(" 1.0 ".into()).sort_key_with(&scale)
        );
        // and the number it writes under the reading `--as=number`
        // asks for
        with_key_reading(Some(KeyReading::Number), || {
            assert_eq!(
                Value::Int(1).sort_key_with(&scale),
                Value::Str(" 1.0 ".into()).sort_key_with(&scale)
            )
        });
        assert_ne!(
            Value::Str("x".into()).sort_key_with(&scale),
            Value::Str("y".into()).sort_key_with(&scale)
        );
    }

    /// A list and a record are keyed item by item, each item as it
    /// is keyed alone (spec: Lists, "a list or a record is keyed
    /// item by item"): what `=` calls equal is one key, a text is a
    /// text, bytes are their octets, and the order is a tuple's.
    #[test]
    fn a_structure_is_keyed_by_its_items() {
        let scale = |_: &str| None;
        let key = |v: &Value| v.sort_key_with(&scale);
        let list = |items: Vec<Value>| Value::list(items);
        let hash = |k: &SortKey| {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            k.hash(&mut h);
            h.finish()
        };
        // 1 and 1.0 are one item, as they are one value
        let (a, b) = (
            key(&list(vec![Value::Int(1)])),
            key(&list(vec![Value::Float(1.0)])),
        );
        assert_eq!(a, b);
        assert_eq!(hash(&a), hash(&b));
        // -0.0 and 0.0 too, at any depth
        assert_eq!(
            key(&list(vec![list(vec![Value::Float(-0.0)])])),
            key(&list(vec![list(vec![Value::Float(0.0)])]))
        );
        // a text is a text beside the number it writes
        assert_ne!(
            key(&list(vec![Value::Str("1".into())])),
            key(&list(vec![Value::Int(1)]))
        );
        // and the number under the reading a keyed command asks for
        with_key_reading(Some(KeyReading::Number), || {
            assert_eq!(
                key(&list(vec![Value::Str("1".into())])),
                key(&list(vec![Value::Int(1)]))
            )
        });
        // bytes of one length are told apart by their octets
        let bytes = |b: &[u8]| Value::Bytes(std::sync::Arc::from(b));
        assert_ne!(
            key(&list(vec![bytes(b"abcdefgh")])),
            key(&list(vec![bytes(b"abcdefgi")]))
        );
        assert_eq!(
            key(&list(vec![bytes(b"abcdefgh")])),
            key(&list(vec![bytes(b"abcdefgh")]))
        );
        // numbers order as numbers, and a list stands before any it
        // begins
        let mut lists = vec![
            list(vec![Value::Int(10)]),
            list(vec![Value::Int(9), Value::Int(5)]),
            list(vec![Value::Int(100)]),
            list(vec![Value::Int(9)]),
            list(vec![]),
        ];
        lists.sort_by(|x, y| x.compare_with(y, &scale));
        assert_eq!(
            lists
                .iter()
                .map(Value::to_quarb)
                .collect::<Vec<_>>()
                .join(" "),
            "@() @(9) @(9; 5) @(10) @(100)"
        );
        // a record by its fields in the order written: the name,
        // then the value
        let record = |fields: Vec<(&str, Value)>| {
            Value::record(
                fields
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), v))
                    .collect(),
            )
        };
        assert_eq!(
            key(&record(vec![("a", Value::Int(2))])),
            key(&record(vec![("a", Value::Float(2.0))]))
        );
        assert_ne!(
            key(&record(vec![("a", Value::Int(1)), ("b", Value::Int(2))])),
            key(&record(vec![("b", Value::Int(2)), ("a", Value::Int(1))]))
        );
        // scalars, then lists, then records
        assert!(
            key(&Value::Str("z".into()))
                .cmp_key(&key(&list(vec![])))
                .is_lt()
        );
        assert!(
            key(&list(vec![Value::Str("z".into())]))
                .cmp_key(&key(&record(vec![("a", Value::Null)])))
                .is_lt()
        );
    }

    #[test]
    fn json_rendering() {
        let obj = Value::record(vec![
            ("name".into(), Value::Str("A\"da\n".into())),
            ("age".into(), Value::Int(36)),
            ("score".into(), Value::Float(2.5)),
            ("ok".into(), Value::Bool(true)),
            ("gone".into(), Value::Null),
            (
                "tags".into(),
                Value::list(vec![Value::Str("x".into()), Value::Int(1)]),
            ),
        ]);
        assert_eq!(
            obj.to_json(),
            r#"{"name": "A\"da\n", "age": 36, "score": 2.5, "ok": true, "gone": null, "tags": ["x", 1]}"#
        );
        // Display of a record is its Quarb form; an
        // empty record is falsy
        assert_eq!(
            obj.to_quarb(),
            "%(name = \"A\\\"da\n\"; age = 36; score = 2.5; ok = true; gone = null; tags = @(\"x\"; 1))"
        );
        assert_eq!(obj.to_string(), obj.to_quarb());
        assert!(!Value::record(Vec::new()).is_truthy());
        assert_eq!(Value::list(Vec::new()).to_quarb(), "@()");
        assert_eq!(Value::record(Vec::new()).to_quarb(), "%()");
        // a hyphenated name is a bare key; a key the constructor
        // would not read bare quotes
        assert_eq!(
            Value::record(vec![("my-key".into(), Value::Int(1))]).to_quarb(),
            "%(my-key = 1)"
        );
        assert_eq!(
            Value::record(vec![("my key".into(), Value::Int(1))]).to_quarb(),
            "%(\"my key\" = 1)"
        );
        // top-level list display (string coercion) is unchanged
        // (join, not the Quarb form — that is display_form's job)
        assert_eq!(
            Value::list(vec![Value::Str("a".into()), Value::Str("b".into())]).to_string(),
            "a, b"
        );
    }
}

/// Whether a text stands between quotes as it is: nothing in it is
/// an escape or an opener to the lexer.
fn stands_plain(text: &str) -> bool {
    let bare: String = text.chars().filter(|c| *c != '"').collect();
    quarb_string(&bare).len() == bare.len() + 2
}

/// A name as a translator writes it into a query (a key of the
/// source's: a JSON member, an element): bare where it lexes as a
/// name, in single quotes where nothing in it needs an escape, and
/// as a string is printed otherwise. One writer for the translators,
/// beside the lexer that reads it (jq2quarb and xpath2quarb each had
/// a copy, and a quote or a backslash in a name had been written as
/// it stood by both).
pub fn quote_name(name: &str) -> String {
    // Bare where a bare step spells the name, which the lexer and
    // the parser are asked ([`crate::bare_step_spells`]), as the
    // engine's own writer of a path asks them. (The characters alone
    // were looked at, and a name of letters, digits, `.`, `-` and
    // `_` is not always one a bare step reads as itself: `a--b` is an
    // edge step, `..` the parent, `_` and `-` alone no name. So
    // `jq2quarb '.["a--b"]'` wrote `/a--b::`, which answers nothing
    // and says nothing, and `.["_"]` a query that does not parse.
    // The review of 2026-12-17, bridges-sql B-N1.)
    let bare = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_'))
        && (name.chars().all(char::is_alphanumeric) || crate::bare_step_spells(name));
    if bare {
        name.to_string()
    } else if !name.contains('\'') && stands_plain(name) {
        format!("'{name}'")
    } else {
        quarb_string(name)
    }
}

/// A text as a translator writes it into a query, reading back as
/// the same text: between double quotes as it stands where nothing
/// needs an escape, between single quotes where a double quote is
/// all it holds, and escaped as a string is printed otherwise.
pub fn quote_text(text: &str) -> String {
    if !text.contains('"') && stands_plain(text) {
        format!("\"{text}\"")
    } else if !text.contains('\'') && stands_plain(text) {
        format!("'{text}'")
    } else {
        quarb_string(text)
    }
}

/// A string as a Quarb literal: double-quoted — the quote every
/// keyboard layout has — with `"`, `\`, and a `$` that would open an
/// expansion escaped, so the result reparses exactly: the `${` of a
/// hole, and what opens one without braces, `$.name`, `$_` and an
/// accessor's word (the lexer says which). Any other `$` is literal
/// in a double-quoted string and stands as it is. The single-quoted
/// verbatim form stays as input.
pub fn quarb_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            // a mark's two signs are literal together, and read
            // together: neither opens an expansion
            '$' if chars.get(i + 1) == Some(&'$') => {
                out.push_str("$$");
                i += 1;
            }
            '$' if chars.get(i + 1) == Some(&'{')
                || crate::syntax::lexer::bare_expansion(&chars, i).is_some() =>
            {
                out.push('\\');
                out.push('$');
            }
            // `(_` opens the rounded hole; `\(` is the literal. (The
            // opener was `(,` before draft 166, and this arm still
            // escaped that one: a printed "n(_1 + 1)" read back as an
            // interpolation.)
            '(' if chars.get(i + 1) == Some(&'_') => {
                out.push('\\');
                out.push('(');
            }
            _ => out.push(c),
        }
        i += 1;
    }
    out.push('"');
    out
}

/// A record key as written in `%(k = v)`: bare when the
/// constructor reads it bare as that key, quoted otherwise.
pub fn quarb_key(k: &str) -> String {
    if is_bare_key(k) {
        k.to_string()
    } else {
        quarb_string(k)
    }
}

/// A header name as the table literal writes it (ruling
/// 2026-11-10). Where the names are paths of levels, the path, its
/// segments glued by colons and each written as a key, `bar:A`,
/// `sales:"2019"`; else the one name as a key, so a title with a
/// colon is quoted, `"Time (HH:MM)"`, and reads back as one name.
pub fn header_spelling(name: &str, levels: bool) -> String {
    if !levels || !name.contains(':') {
        return quarb_key(name);
    }
    name.split(':').map(quarb_key).collect::<Vec<_>>().join(":")
}

/// Whether the constructor reads `k` unquoted as the text key `k`:
/// a name — a letter, then letters, digits, `_` and single inner
/// hyphens (`in-degree`, `x-1`) — that is no boolean word and no
/// literal (`true`, `null`, `nan` written bare are typed keys);
/// `_` opens the cursor record, so a key starting with it is
/// quoted; and `.N`, the key of an anonymous regula in `%%.`.
pub fn is_bare_key(k: &str) -> bool {
    if k.len() > 1 && k.starts_with('.') && k[1..].bytes().all(|c| c.is_ascii_digit()) {
        return true;
    }
    let mut cs = k.chars();
    matches!(cs.next(), Some(c) if c.is_alphabetic())
        && cs.all(|c| c.is_alphanumeric() || c == '_' || c == '-')
        && !k.ends_with('-')
        && !k.contains("--")
        && !is_bool_word(k)
        && !matches!(k, "true" | "false" | "null" | "nan" | "inf")
}

#[cfg(test)]
mod list_column_tests {
    //! The list column type, `tags<@(text)>` (the user's words of
    //! 2026-12-08 and 12-09, AS163): its word, and the cast of a
    //! cell under the declaration.
    use super::*;

    fn s(x: &str) -> Value {
        Value::Str(x.to_string())
    }

    fn l(items: Vec<Value>) -> Value {
        Value::list(items)
    }

    #[test]
    fn the_type_has_its_word() {
        let ints = ColumnType::from_word("@(int)").unwrap();
        assert_eq!(
            ints,
            ColumnType::List(std::sync::Arc::new(ColumnType::Integer))
        );
        assert_eq!(ints.word(), "@(int)");
        assert_eq!(ints.trait_word(), "@(int)");
        // the items' type by any of its words, a unit and the open
        // unit among them
        assert_eq!(
            ColumnType::from_word("@(_*)").unwrap().trait_word(),
            "@(_*)"
        );
        assert_eq!(
            ColumnType::from_word("@(quantity)").unwrap().word(),
            "@(quantity)"
        );
        assert_eq!(ColumnType::from_word("@(_km)").unwrap().word(), "@(_km)");
        assert_eq!(
            ColumnType::from_word("@( text )").unwrap().word(),
            "@(text)"
        );
        // one scalar type: no list of lists, none of tuples, and no
        // second word
        for no in [
            "@()",
            "@(nope)",
            "@((int; text))",
            "@(@(int))",
            "@(int; text)",
        ] {
            assert_eq!(ColumnType::from_word(no), None, "{no}");
        }
        // the tuple's word is its own still
        assert!(matches!(
            ColumnType::from_word("(int; text)"),
            Some(ColumnType::Tuple(_))
        ));
    }

    #[test]
    fn a_cell_casts_item_by_item() {
        let ints = ColumnType::from_word("@(int)").unwrap();
        // every item to the items' type, whatever the length
        assert_eq!(
            cast_cell(&l(vec![s("3"), Value::Int(5), Value::Float(7.0)]), &ints),
            Some(l(vec![Value::Int(3), Value::Int(5), Value::Int(7)]))
        );
        assert_eq!(cast_cell(&l(vec![]), &ints), Some(l(vec![])));
        // null is the missing value, in the column and in a list
        assert_eq!(cast_cell(&Value::Null, &ints), Some(Value::Null));
        assert_eq!(
            cast_cell(&l(vec![Value::Int(1), Value::Null]), &ints),
            Some(l(vec![Value::Int(1), Value::Null]))
        );
        // a scalar is a list of one
        assert_eq!(
            cast_cell(&Value::Int(4), &ints),
            Some(l(vec![Value::Int(4)]))
        );
        assert_eq!(cast_cell(&s("4"), &ints), Some(l(vec![Value::Int(4)])));
        // an item that does not cast refuses the cell
        assert_eq!(cast_cell(&l(vec![Value::Int(1), s("a")]), &ints), None);
        assert_eq!(cast_cell(&s("a"), &ints), None);
        // no list of lists, under text either: the top has a text
        // for every scalar, and a structure is none
        let texts = ColumnType::from_word("@(text)").unwrap();
        assert_eq!(cast_cell(&l(vec![l(vec![Value::Int(1)])]), &ints), None);
        assert_eq!(cast_cell(&l(vec![l(vec![Value::Int(1)])]), &texts), None);
        assert_eq!(
            cast_cell(&l(vec![Value::Int(1), s("x")]), &texts),
            Some(l(vec![s("1"), s("x")]))
        );
        assert_eq!(
            cast_cell(
                &Value::record(vec![("a".to_string(), Value::Int(1))]),
                &texts
            ),
            None
        );
    }
}

#[cfg(test)]
mod one_pass_typing_tests {
    //! The builder types a column as the pass over the held cells
    //! types it: the same rule, met one cell at a time.
    use super::*;

    fn s(x: &str) -> Value {
        Value::Str(x.to_string())
    }

    fn both(rows: Vec<Vec<Value>>) -> (Table, Table) {
        let header = Some((0..rows[0].len()).map(|j| format!("c{j}")).collect());
        let one = Table::typed(header.clone(), rows.clone(), Vec::new()).unwrap();
        let two = Table::assemble(header, rows, Vec::new(), 0, None)
            .retyped()
            .unwrap();
        (one, two)
    }

    #[test]
    fn the_leader_meets_the_pass() {
        let rows = vec![
            vec![
                s("1"),
                s("1.50"),
                s("1.50"),
                s("3 kg"),
                s("true"),
                Value::Null,
                s("2024-01-02"),
                s("x"),
            ],
            vec![
                s("2"),
                s("2"),
                s("x"),
                s("4 kg"),
                s("false"),
                Value::Null,
                s("2024-01-03T04:05:06Z"),
                Value::Int(1),
            ],
            vec![
                s("3"),
                Value::Null,
                s("2.5"),
                s("5 m"),
                s("1"),
                Value::Null,
                s("nope"),
                Value::Float(2.5),
            ],
        ];
        let (one, two) = both(rows);
        assert_eq!(one, two);
        assert_eq!(
            one.types(),
            vec![
                ColumnType::Integer,
                ColumnType::Float,
                ColumnType::Text,
                ColumnType::Text,
                ColumnType::Text,
                ColumnType::Text,
                ColumnType::Text,
                ColumnType::Text,
            ]
        );
        // the text that looked numeric first keeps its spelling
        assert_eq!(one.cell(0, 2), s("1.50"));
        assert_eq!(one.cell(1, 7), s("1"));
    }

    #[test]
    fn the_late_widenings() {
        // ints for a long run, then a float; then a word
        let mut rows: Vec<Vec<Value>> = (0..200)
            .map(|i| vec![s(&i.to_string()), s(&i.to_string())])
            .collect();
        rows.push(vec![s("0.5"), s("w")]);
        let (one, two) = both(rows);
        assert_eq!(one, two);
        assert_eq!(one.types(), vec![ColumnType::Float, ColumnType::Text]);
        assert_eq!(one.cell(3, 0), Value::Float(3.0));
        assert_eq!(one.cell(3, 1), s("3"));
        // quantities of one dimension, then of two
        let (one, two) = both(vec![vec![s("3 kg"), s("3 kg")], vec![s("4 kg"), s("4 m")]]);
        assert_eq!(one, two);
        assert_eq!(one.types(), vec![ColumnType::Quantity, ColumnType::Text]);
        // a projector cell keeps the column raw
        let p = Value::projection(1, "k".to_string());
        let (one, two) = both(vec![vec![p.clone(), s("1")], vec![s("2"), s("2")]]);
        assert_eq!(one, two);
        assert_eq!(one.cell(0, 0), p);
        assert_eq!(one.cell(1, 1), Value::Int(2));
    }

    #[test]
    fn a_declared_column_casts_or_refuses_as_before() {
        let header = Some(vec!["n".to_string(), "t".to_string()]);
        let declared = vec![Some(ColumnType::Integer), Some(ColumnType::Text)];
        let rows = vec![vec![s("1"), Value::Int(5)], vec![Value::Null, s("x")]];
        let one = Table::typed(header.clone(), rows.clone(), declared.clone()).unwrap();
        let two = Table::assemble(header.clone(), rows, declared.clone(), 0, None)
            .retyped()
            .unwrap();
        assert_eq!(one, two);
        assert_eq!(one.cell(0, 1), s("5"));
        let bad = vec![vec![s("1"), s("a")], vec![s("x"), s("b")]];
        let e1 = Table::typed(header.clone(), bad.clone(), declared.clone()).unwrap_err();
        let e2 = Table::assemble(header, bad, declared, 0, None)
            .retyped()
            .unwrap_err();
        assert_eq!(e1, e2);
        assert!(
            e1.contains("column 'n' is declared int, and row 2 holds \"x\""),
            "{e1}"
        );
    }

    #[test]
    fn text_rows_read_as_records_do() {
        let cols = vec!["a".to_string(), "b".to_string()];
        let mut by_text = TableBuilder::shaped(Some(cols.clone()), Vec::new());
        by_text.push_text_row(&["1", ""]);
        by_text.push_text_row(&["2", "x", "extra"]);
        by_text.push_text_row(&["3"]);
        let mut by_record = TableBuilder::shaped(Some(cols), Vec::new());
        by_record.push_record(vec![("a".to_string(), s("1"))]);
        by_record.push_record(vec![("a".to_string(), s("2")), ("b".to_string(), s("x"))]);
        by_record.push_record(vec![("a".to_string(), s("3"))]);
        assert_eq!(by_text.finish().unwrap(), by_record.finish().unwrap());
    }

    #[test]
    fn a_declared_date_says_when_at_its_own_precision() {
        let kind = |text: &str| Value::declared_when(text).map(|v| v.to_string());
        // a full date and a timestamp: the instant
        assert_eq!(kind("1776-02-17").as_deref(), Some("1776-02-17"));
        assert!(matches!(
            Value::declared_when("1776-02-17T10:30:00Z"),
            Some(Value::Instant { .. })
        ));
        // a year, and a year and a month: the calendar period
        assert!(matches!(
            Value::declared_when("1776"),
            Some(Value::Period { .. })
        ));
        assert_eq!(kind(" 1776 ").as_deref(), Some("1776"));
        assert_eq!(kind("1776-02").as_deref(), Some("1776-02"));
        // wording, a number that is no year, a month of one digit
        for none in [
            "17 February 1776",
            "12",
            "1776-2",
            "1776-",
            "-1776",
            "false",
            "",
        ] {
            assert_eq!(Value::declared_when(none), None, "{none}");
        }
    }
}
