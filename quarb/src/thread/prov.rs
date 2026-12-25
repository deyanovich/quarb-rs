//! Provenance: where a value was read (the node and the command),
//! and the origins a thread's topic carries as it is combined.

use crate::thread::Position;

/// The most origins a value keeps by name; beyond it only the
/// count grows (`Origins::more`).
pub const ORIGIN_CAP: usize = 8;

/// The name of a property a read was of, as a symbol: an origin is
/// copied with every value that keeps it, and a name is the same few
/// words for every row of a source. [`Field::NONE`] where the read
/// was of the node's own value, a core field or a metadata key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Field(u32);

/// The names behind the symbols, for the life of the process: a
/// source has few property names, and a symbol must mean one name
/// wherever its origin goes (a register, a session's memory, another
/// thread of the machine).
fn fields() -> &'static std::sync::Mutex<(
    std::collections::HashMap<std::sync::Arc<str>, u32>,
    Vec<std::sync::Arc<str>>,
)> {
    static FIELDS: std::sync::OnceLock<
        std::sync::Mutex<(
            std::collections::HashMap<std::sync::Arc<str>, u32>,
            Vec<std::sync::Arc<str>>,
        )>,
    > = std::sync::OnceLock::new();
    FIELDS.get_or_init(Default::default)
}

impl Field {
    /// No property: the node's own value was read.
    pub const NONE: Field = Field(0);

    /// Every property of the node, read at once: the row read whole
    /// (`| %` on a node, a row of `@| #`), which is one value with
    /// one origin. A field read back from such a record is the
    /// node's property of that name ([`Field::of`]), and the record
    /// itself is the node's, with no field.
    pub const ALL: Field = Field(u32::MAX);

    /// The symbol of the property `name`.
    pub fn of(name: &str) -> Field {
        // A query reads a handful of properties, each on every row:
        // the last few asked are answered on the thread, with no lock
        // and no hash (the lock was in every read of a projection,
        // four to five percent of a query over a file's rows).
        thread_local! {
            static LATELY: std::cell::RefCell<Vec<(std::sync::Arc<str>, Field)>> =
                const { std::cell::RefCell::new(Vec::new()) };
        }
        if let Some(field) = LATELY.with(|l| {
            l.borrow()
                .iter()
                .find(|(held, _)| &**held == name)
                .map(|(_, field)| *field)
        }) {
            return field;
        }
        let (field, held) = Field::interned(name);
        LATELY.with(|l| {
            let mut l = l.borrow_mut();
            if l.len() >= 8 {
                l.remove(0);
            }
            l.push((held, field));
        });
        field
    }

    /// The symbol of `name` from the table of the process, with the
    /// name as the table holds it.
    fn interned(name: &str) -> (Field, std::sync::Arc<str>) {
        let mut held = fields().lock().unwrap_or_else(|e| e.into_inner());
        if let Some((name, &at)) = held.0.get_key_value(name) {
            return (Field(at), name.clone());
        }
        let name: std::sync::Arc<str> = name.into();
        held.1.push(name.clone());
        // (the symbols count from one: zero is no property)
        let at = held.1.len() as u32;
        held.0.insert(name.clone(), at);
        (Field(at), name)
    }

    /// The property's name; `None` where the read was of no
    /// property.
    pub fn name(self) -> Option<String> {
        let held = fields().lock().unwrap_or_else(|e| e.into_inner());
        (self.0 as usize)
            .checked_sub(1)
            .and_then(|at| held.1.get(at))
            .map(|name| name.to_string())
    }

    pub fn is_none(self) -> bool {
        self.0 == 0
    }

    pub fn is_all(self) -> bool {
        self == Field::ALL
    }
}

/// Where a value was read: a node, and the pipeline command (1-based
/// ordinal of the top-level command; 0 = branch level) during which
/// it was read, the coordinate a thread's provenance is made of; and
/// with the coordinate the property the read was of, so that the
/// value knows which datum of the node it was read from (spec:
/// Provenance of a Value; the user's ruling of 2026-12-05, D5.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Origin {
    pub position: Position,
    pub command: u32,
    pub field: Field,
}

impl Default for Origin {
    fn default() -> Self {
        Origin {
            position: Position(0),
            command: 0,
            field: Field::NONE,
        }
    }
}

impl Origin {
    /// A read of the node's own value at a coordinate.
    pub fn at(position: Position, command: u32) -> Origin {
        Origin {
            position,
            command,
            field: Field::NONE,
        }
    }

    /// Whether the two were read at one coordinate, whatever property
    /// each read there.
    pub fn same_coordinate(&self, other: &Origin) -> bool {
        self.position == other.position && self.command == other.command
    }
}

/// The data points of one source that a value was read from, kept
/// once the value no longer keeps every origin by name (spec:
/// Provenance of a Value, the first of the three layers: "for each
/// source the value was read from, the number of its data points
/// there ... always kept, so no source of a value goes unnamed"). A
/// data point is a node, counted once however many commands or
/// properties were read at it.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    /// The source: the mount's index, the high byte of a node's id
    /// (zero under an apex mount, whose nodes fill the id).
    pub source: u8,
    /// The data points counted.
    pub count: u64,
    /// Whether `count` is their number, or an upper bound of it (the
    /// `≤` of the line, `at-most` in the record).
    pub exact: bool,
    /// A node above every data point, the nearest known; `None`
    /// where none is known but the source's root.
    pub ancestor: Option<Position>,
    /// The least and the greatest id counted, and the id counted
    /// last.
    lo: u64,
    hi: u64,
    last: u64,
    /// The ids counted, while they are a few runs of evenly spaced
    /// ids (the rows of a file in their order, every other row of
    /// it): the span then tells its data points apart, and one met
    /// again is not counted again. `None` once they are no such
    /// runs: the span knows its data points by their range alone, an
    /// id outside the range is new for sure, and one inside it is
    /// counted, which makes the count an upper bound.
    runs: Option<Vec<Run>>,
    /// What the paths of the data points share, kept from the moment
    /// the span no longer tells them apart ([`Shared`]): `None` while
    /// the runs hold, when a reader walks the points instead
    /// ([`Span::points`]).
    shared: Option<Shared>,
}

/// One step of a path as a node answers it: the mark before it (`/`,
/// or `!` where the path enters a grafted document), the name as it
/// is written, and the ordinal after it, `[2]` or nothing, kept
/// while the data points agree in it.
type Step = (char, String, Option<String>);

/// The steps of a path as a node answers it: for each, the mark
/// before it, the name as it is written, in its quotes where it has
/// them, and the ordinal after it, `[2]`, where it has one. `None`
/// for a text that is no such path.
pub(crate) fn path_steps(path: &str) -> Option<Vec<(char, &str, &str)>> {
    let mut steps = Vec::new();
    let mut rest = path;
    while !rest.is_empty() {
        let mark = rest.chars().next().filter(|c| matches!(c, '/' | '!'))?;
        let body = &rest[1..];
        // the step's end: the next mark outside quotes
        let mut quoted = false;
        let mut escaped = false;
        let mut end = body.len();
        for (at, c) in body.char_indices() {
            if quoted {
                match c {
                    '\\' if !escaped => escaped = true,
                    '"' if !escaped => quoted = false,
                    _ => escaped = false,
                }
            } else if c == '"' {
                quoted = true;
            } else if matches!(c, '/' | '!') {
                end = at;
                break;
            }
        }
        let step = &body[..end];
        // (the ordinal among siblings of one name is the path's and
        // no part of the name)
        let (name, ordinal) = match step.rfind('[') {
            Some(at)
                if at > 0
                    && step.ends_with(']')
                    && step.len() > at + 2
                    && step[at + 1..step.len() - 1]
                        .bytes()
                        .all(|b| b.is_ascii_digit()) =>
            {
                step.split_at(at)
            }
            _ => (step, ""),
        };
        if !name.is_empty() {
            steps.push((mark, name, ordinal));
        }
        rest = &body[end..];
    }
    Some(steps)
}

/// What the paths of a span's data points share (spec: Provenance of
/// a Value; the user's rulings of 2026-12-23 on L126 and L127): step
/// by step from the source's root while the points agree in the
/// step's name, a step with its ordinal where they agree in that too.
/// A span that tells its points apart keeps none of this, and a
/// reader walks its points. From the moment it does not, the steps
/// are kept here and cut as each further point comes in, so that the
/// entry's path is what the paths share in every case, where it fell
/// back to the nearest node above the points (L127, "agreed, (b)").
///
/// A point under the parent of the point before it differs from that
/// one in its last step alone, so it is asked its parent and its
/// name and no path: the rows of a file, of a table, the lines of a
/// speech. A point under another parent is asked its path once.
/// Where nothing is left to compare, nothing is asked.
#[derive(Clone, Debug, PartialEq)]
struct Shared {
    steps: Vec<Step>,
    /// The point met last: its id, its parent, the number of steps
    /// of its path and its name.
    last: Option<(u64, Option<u64>, usize, Option<String>)>,
}

impl Shared {
    /// Nothing shared: the path of such a span is that of the node
    /// above its points.
    fn none() -> Shared {
        Shared {
            steps: Vec::new(),
            last: None,
        }
    }

    /// What the paths of `ids` share, each asked of the run in
    /// progress ([`crate::value::ambient::point`]): nothing where no
    /// run answers.
    fn walk(ids: impl Iterator<Item = u64>) -> Shared {
        let mut shared: Option<Shared> = None;
        for id in ids {
            match &mut shared {
                None => {
                    let mut first = Shared::none();
                    first.take_path(id);
                    shared = Some(first);
                }
                Some(held) => held.meet(id),
            }
            if shared.as_ref().is_some_and(|held| held.steps.is_empty()) {
                break;
            }
        }
        shared.unwrap_or_else(Shared::none)
    }

    /// One more data point.
    fn meet(&mut self, id: u64) {
        if self.steps.is_empty() {
            return;
        }
        if let Some((last, last_parent, last_len, last_name)) = &mut self.last {
            if *last == id {
                return;
            }
            let Some((parent, name, _)) = crate::value::ambient::point(id, false) else {
                self.steps.clear();
                return;
            };
            if parent.is_some() && parent == *last_parent {
                // (a sibling of the point before: the same steps but
                // the last, which has its name or another)
                let at = last_len.saturating_sub(1);
                if self.steps.len() > at {
                    if name == *last_name {
                        self.steps[at].2 = None;
                    } else {
                        self.steps.truncate(at);
                    }
                }
                *last = id;
                *last_name = name;
                return;
            }
        }
        self.take_path(id);
    }

    /// The point's own path, asked whole: the first point's, and
    /// that of a point under another parent than the one before it.
    fn take_path(&mut self, id: u64) {
        let first = self.last.is_none();
        let read = crate::value::ambient::point(id, true);
        let Some((parent, name, Some(path))) = read else {
            self.steps.clear();
            return;
        };
        let Some(steps) = path_steps(&path) else {
            self.steps.clear();
            return;
        };
        if first {
            self.steps = steps
                .iter()
                .map(|(mark, name, ordinal)| (*mark, name.to_string(), Some(ordinal.to_string())))
                .collect();
        } else {
            let mut kept = 0;
            for ((mark, held, ordinal), (m, n, o)) in self.steps.iter_mut().zip(&steps) {
                if *mark != *m || held.as_str() != *n {
                    break;
                }
                if ordinal.as_deref() != Some(*o) {
                    *ordinal = None;
                }
                kept += 1;
            }
            self.steps.truncate(kept);
        }
        self.last = Some((id, parent, steps.len(), name));
    }

    /// What these points share with those of `other`.
    fn cut(&mut self, other: &Shared) {
        let mut kept = 0;
        for ((mark, name, ordinal), (m, n, o)) in self.steps.iter_mut().zip(&other.steps) {
            if *mark != *m || name != n {
                break;
            }
            if ordinal != o {
                *ordinal = None;
            }
            kept += 1;
        }
        self.steps.truncate(kept);
        // (the next point is asked its path: the last one met is of
        // one of the two)
        self.last = None;
    }

    /// The shared steps as a path, `/` where there is none.
    fn written(&self) -> String {
        if self.steps.is_empty() {
            return "/".to_string();
        }
        let mut out = String::new();
        for (mark, name, ordinal) in &self.steps {
            out.push(*mark);
            out.push_str(name);
            out.push_str(ordinal.as_deref().unwrap_or(""));
        }
        out
    }
}

/// A run of evenly spaced ids: the first, the step, how many.
type Run = (u64, u64, u64);

/// The most runs a span tells its data points apart by.
const RUNS: usize = 8;

/// The most data points of one span that are counted one by one into
/// another that may share them; a larger one is added whole, to an
/// upper bound.
const TOLD_APART: u64 = 65_536;

fn in_run((start, step, len): Run, id: u64) -> bool {
    if len == 1 {
        return id == start;
    }
    id >= start && (id - start) % step == 0 && (id - start) / step < len
}

/// The source of a node by its id: the mount's index rides the high
/// byte, and an adapter's own ids stay below it (the contract of the
/// mount layer).
fn source_of(p: Position) -> u8 {
    (p.0 >> 56) as u8
}

impl Span {
    fn of(p: Position) -> Span {
        Span {
            source: source_of(p),
            count: 1,
            exact: true,
            ancestor: Some(p),
            lo: p.0,
            hi: p.0,
            last: p.0,
            runs: Some(vec![(p.0, 1, 1)]),
            shared: None,
        }
    }

    /// A node of this source by its id, for a layer that names the
    /// source.
    pub fn any_node(&self) -> Position {
        Position(self.lo)
    }

    /// Whether the id was counted, where the span tells.
    fn holds(&self, id: u64) -> Option<bool> {
        self.runs
            .as_ref()
            .map(|runs| runs.iter().any(|run| in_run(*run, id)))
    }

    /// One more read at `p`, a node of this source.
    fn count(&mut self, p: Position) {
        let id = p.0;
        if id == self.last {
            return;
        }
        match self.holds(id) {
            // a data point counted before: nothing is added
            Some(true) => {
                self.last = id;
                return;
            }
            // a new one for sure: it goes on a run where it fits
            Some(false) => {
                let runs = self.runs.as_mut().expect("held above");
                let fits = match runs.last_mut() {
                    Some((start, step, len)) if *len == 1 && id > *start => {
                        *step = id - *start;
                        *len = 2;
                        true
                    }
                    Some((start, step, len)) if *len > 1 && id == *start + *step * *len => {
                        *len += 1;
                        true
                    }
                    _ => false,
                };
                if !fits {
                    if runs.len() < RUNS {
                        runs.push((id, 1, 1));
                    } else {
                        // no longer a few runs: the range from here,
                        // and what the points' paths share, walked
                        // once now and kept as the others come in
                        let known: Vec<u64> = runs
                            .iter()
                            .flat_map(|&(start, step, len)| (0..len).map(move |k| start + step * k))
                            .collect();
                        self.runs = None;
                        self.shared =
                            Some(Shared::walk(known.into_iter().chain(std::iter::once(id))));
                    }
                }
            }
            // known by its range alone: an id inside it may have been
            // counted
            None => {
                if id >= self.lo && id <= self.hi {
                    self.exact = false;
                }
                if let Some(shared) = &mut self.shared {
                    shared.meet(id);
                }
            }
        }
        self.lo = self.lo.min(id);
        self.hi = self.hi.max(id);
        self.count = self.count.saturating_add(1);
        self.last = id;
        self.ancestor = self.ancestor.and_then(|a| above(a, p));
    }

    /// The data points counted, each once, where the span still tells
    /// them apart: `None` once it knows them by their range alone.
    /// For a reader that asks something of each, the path they share
    /// (spec: Provenance of a Value): the span itself keeps numbers
    /// alone, so that a point costs a comparison as it comes in.
    pub fn points(&self) -> Option<Vec<Position>> {
        self.ids().map(|ids| ids.map(Position).collect())
    }

    /// What the paths of the data points share, where the span keeps
    /// it: `None` while it tells its points apart, when a reader
    /// walks them ([`points`](Self::points)).
    pub fn shared_path(&self) -> Option<String> {
        self.shared.as_ref().map(Shared::written)
    }

    /// The ids of the runs, each once.
    fn ids(&self) -> Option<impl Iterator<Item = u64> + '_> {
        self.runs.as_ref().map(|runs| {
            runs.iter()
                .flat_map(|&(start, step, len)| (0..len).map(move |k| start + step * k))
        })
    }

    /// The data points of `other`, a span of the same source, with
    /// these: the same data points add nothing, those told apart are
    /// counted one by one, and two spans that are not add up, exactly
    /// where they stand apart in the source and to an upper bound
    /// where they may share a data point.
    fn take(&mut self, other: &Span) {
        let ancestor = match (self.ancestor, other.ancestor) {
            (Some(a), Some(b)) => above(a, b),
            _ => None,
        };
        if self.runs.is_some() && self.runs == other.runs {
            self.ancestor = ancestor;
            return;
        }
        let apart = other.lo > self.hi || other.hi < self.lo;
        if other.count <= TOLD_APART
            && (self.runs.is_some() || apart)
            && let Some(theirs) = other.ids()
        {
            // (the ancestor is settled once, above: not asked for
            // each id)
            let mine = self.ancestor.take();
            for id in theirs {
                self.count(Position(id));
            }
            self.exact = self.exact && other.exact;
            self.ancestor = mine.and(ancestor);
            return;
        }
        // (what the points' paths share, of both: kept where a span
        // no longer tells its points apart, walked once here where
        // it still does)
        let mine = match self.shared.take() {
            Some(kept) => kept,
            None => self.ids().map_or_else(Shared::none, Shared::walk),
        };
        let theirs = match &other.shared {
            Some(kept) => kept.clone(),
            None => other.ids().map_or_else(Shared::none, Shared::walk),
        };
        let mut shared = mine;
        shared.cut(&theirs);
        self.shared = Some(shared);
        self.exact = self.exact && other.exact && apart;
        self.count = self.count.saturating_add(other.count);
        self.lo = self.lo.min(other.lo);
        self.hi = self.hi.max(other.hi);
        self.last = other.last;
        self.runs = None;
        self.ancestor = ancestor;
    }
}

/// The nearest node above both, as the run in progress answers it;
/// `None` outside a run, and the span then knows no ancestor but its
/// source's root.
fn above(a: Position, b: Position) -> Option<Position> {
    if a == b {
        return Some(a);
    }
    crate::value::ambient::common_ancestor(a.0, b.0).map(Position)
}

thread_local! {
    /// The bound of the origins a value keeps by name, for the run in
    /// progress (`--origins`): eight where none is set.
    static BOUND: std::cell::Cell<usize> = const { std::cell::Cell::new(ORIGIN_CAP) };
    /// Whether the run in progress tracks where its values were read
    /// (`graph::track`). A value read outside any run is tracked.
    static TRACKED: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// Whether the run in progress tracks its values' origins. Where it
/// does not, no origin is kept and no part is made: a value carries
/// the mark of a withheld property alone.
pub fn tracking() -> bool {
    TRACKED.with(|t| t.get())
}

/// Set tracking for the run that begins, and answer what stood: the
/// caller puts it back when the run ends. `None` keeps what stands,
/// the enclosing run's.
pub(crate) fn set_tracking(track: Option<bool>) -> bool {
    TRACKED.with(|t| match track {
        Some(track) => t.replace(track),
        None => t.get(),
    })
}

pub(crate) fn restore_tracking(track: bool) {
    TRACKED.with(|t| t.set(track));
}

/// The bound in force.
pub fn origin_bound() -> usize {
    BOUND.with(|b| b.get())
}

/// Set the bound for the run that begins, and answer the one that
/// stood: the caller puts it back when the run ends. `None` is the
/// default, eight.
pub(crate) fn set_origin_bound(bound: Option<usize>) -> usize {
    BOUND.with(|b| b.replace(bound.unwrap_or(ORIGIN_CAP)))
}

pub(crate) fn restore_origin_bound(bound: usize) {
    BOUND.with(|b| b.set(bound));
}

/// What a value keeps of its origins, in the layers of the
/// specification (Provenance of a Value). While they are few, the
/// origins themselves: the first distinct coordinates up to the
/// bound ([`origin_bound`]: eight, or what `--origins` asks), each
/// with the properties read at it. A further property of a
/// coordinate that is kept is no further coordinate: a row's ten
/// fields are ten data of one node. Past the bound, a count: for
/// each source the number of the value's data points there
/// ([`Span`]), with the node above them all, so that no source of a
/// value goes unnamed. `more` is how many coordinates were seen and
/// not kept by name, an upper bound that saturates: a value that
/// has been through twenty rounds of unions over a whole context has
/// more history than a counter holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Origins {
    pub known: Vec<Origin>,
    pub more: u32,
    /// Whether a value these origins describe came, in part, from a
    /// property the source withheld (spec: omitted properties): the
    /// commands that would reveal it by order or survival refuse.
    pub omitted: bool,
    /// The data points of each source, once the set is past its
    /// bound; `None` while every origin is kept by name. Shared: a
    /// value copied from thread to thread copies a count, not the
    /// spans.
    pub many: Option<std::sync::Arc<Vec<Span>>>,
    /// For the value of an aggregate at the top level of a query,
    /// past its bound: the text of the query before the aggregate,
    /// which returns the data points when it is run.
    pub query: Option<std::sync::Arc<str>>,
    /// The kept origins by what an insertion asks of them, for a set
    /// kept large (`--origins all`, a bound in the thousands): built
    /// once the set holds [`INDEXED`] origins, so that every origin
    /// of a fold over a file is not held against every other. A set
    /// under the default bound never has one.
    pub(crate) index: Option<std::sync::Arc<Index>>,
}

/// A set this large keeps an index of what it holds.
const INDEXED: usize = 32;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Index {
    origins: std::collections::HashSet<Origin>,
    coordinates: std::collections::HashSet<(Position, u32)>,
    nodes: std::collections::HashSet<Position>,
}

impl Index {
    fn of(known: &[Origin]) -> Index {
        let mut index = Index::default();
        for o in known {
            index.add(*o);
        }
        index
    }

    fn add(&mut self, o: Origin) {
        self.origins.insert(o);
        self.coordinates.insert((o.position, o.command));
        self.nodes.insert(o.position);
    }
}

/// One more data point of a set past its bound, among the spans of
/// its sources.
///
/// A node that its adapter made, as a model elevates one, is no data
/// point of a source: the data points of the value it was made from
/// are (the user's words of 2026-12-23, "Agreed on elevated nodes:
/// resolve to actual sources", which avoids the model's layer). They
/// are counted in its place as it comes in, each once where they are
/// told apart, and where the node's own set is a count, its spans
/// are taken ([`Span::take`]: to an upper bound where they may share
/// a data point with what is held). So a set past its bound is of
/// data points from the start, whatever a model made of them on the
/// way, and what their paths share is kept as for any other. The run
/// answers the node's origins ([`crate::value::ambient::made_from`]);
/// outside a run a node counts as the point it is, and the reader of
/// the entry leads it through where the span still tells it apart.
/// Until then the count was of the model's nodes, at their
/// container: `/genres×12`.
fn count_point(spans: &mut Vec<Span>, p: Position) {
    fn count(spans: &mut Vec<Span>, p: Position) {
        match spans.iter_mut().find(|s| s.source == source_of(p)) {
            Some(span) => span.count(p),
            None => spans.push(Span::of(p)),
        }
    }
    let Some(from) = crate::value::ambient::made_from(p.0) else {
        return count(spans, p);
    };
    match &from.many {
        Some(theirs) => {
            for span in theirs.iter() {
                match spans.iter_mut().find(|s| s.source == span.source) {
                    Some(mine) => mine.take(span),
                    None => spans.push(span.clone()),
                }
            }
        }
        None => {
            for (i, k) in from.known.iter().enumerate() {
                if !from.known[..i]
                    .iter()
                    .any(|held| held.position == k.position)
                {
                    count(spans, k.position);
                }
            }
        }
    }
}

impl Origins {
    pub fn at(position: Position, command: u32) -> Origins {
        Origins::of(Origin::at(position, command))
    }

    /// The one origin: none in a run that does not track.
    pub fn of(origin: Origin) -> Origins {
        if !tracking() {
            return Origins::default();
        }
        Origins {
            known: vec![origin],
            ..Origins::default()
        }
    }

    /// Whether one more origin is kept by name whatever it is: the
    /// set is under its bound by its size alone, and takes it with no
    /// question to the run.
    pub(crate) fn has_room(&self) -> bool {
        self.many.is_none() && self.known.len() < origin_bound()
    }

    /// How many distinct coordinates are kept by name.
    pub fn coordinates(&self) -> usize {
        self.known
            .iter()
            .enumerate()
            .filter(|(i, o)| !self.known[..*i].iter().any(|k| k.same_coordinate(o)))
            .count()
    }

    pub fn is_empty(&self) -> bool {
        self.known.is_empty() && self.more == 0
    }

    pub fn insert(&mut self, o: Origin) {
        if !tracking() {
            return;
        }
        // (whether this very read is kept, whether its coordinate
        // is, and whether its node is: one pass over a small set,
        // the index of a large one)
        let (kept, node, coordinates) = match &self.index {
            Some(index) => {
                if index.origins.contains(&o) {
                    return;
                }
                (
                    index.coordinates.contains(&(o.position, o.command)),
                    index.nodes.contains(&o.position),
                    index.coordinates.len(),
                )
            }
            None => {
                let mut kept = false;
                let mut node = false;
                for k in &self.known {
                    if *k == o {
                        return;
                    }
                    kept |= k.same_coordinate(&o);
                    node |= k.position == o.position;
                }
                // (counted only where the answer decides: a new
                // coordinate of a set that keeps every origin so far)
                let coordinates = if kept || self.many.is_some() {
                    0
                } else {
                    self.coordinates()
                };
                (kept, node, coordinates)
            }
        };
        if kept || (self.many.is_none() && coordinates < origin_bound()) {
            self.known.push(o);
            match &mut self.index {
                Some(index) => std::sync::Arc::make_mut(index).add(o),
                None if self.known.len() >= INDEXED => {
                    self.index = Some(std::sync::Arc::new(Index::of(&self.known)));
                }
                None => {}
            }
            return;
        }
        // Past the bound: the coordinate is counted, and its node is
        // a data point of its source unless it is one already kept
        // by name (the same node read at another command).
        self.more = self.more.saturating_add(1);
        let spans = self.spans();
        if !node {
            count_point(spans, o.position);
        }
    }

    /// The spans, opened from the origins kept by name where the set
    /// had none: each kept node a data point, counted exactly, since
    /// the kept are told apart by name.
    fn spans(&mut self) -> &mut Vec<Span> {
        if self.many.is_none() {
            let mut spans: Vec<Span> = Vec::new();
            let mut seen: Vec<Position> = Vec::new();
            for k in &self.known {
                if seen.contains(&k.position) {
                    continue;
                }
                seen.push(k.position);
                count_point(&mut spans, k.position);
            }
            self.many = Some(std::sync::Arc::new(spans));
        }
        std::sync::Arc::make_mut(self.many.as_mut().expect("opened above"))
    }

    /// These origins as those of one field of what they were read
    /// whole: a row read at its node, whole ([`Field::ALL`]) or as
    /// the node itself (no field, as a table's own origins name its
    /// rows), is the row's property `field`, and a read of a
    /// property stays what it is. The data points counted past the
    /// bound are nodes and stay as they are.
    pub(crate) fn narrowed(&self, field: Field) -> Origins {
        let mut out = self.clone();
        let whole = |o: &Origin| o.field.is_all() || o.field.is_none();
        if out.known.iter().any(whole) {
            for o in &mut out.known {
                if whole(o) {
                    o.field = field;
                }
            }
            if out.index.is_some() {
                out.index = Some(std::sync::Arc::new(Index::of(&out.known)));
            }
        }
        out
    }

    pub fn union(&mut self, other: &Origins) {
        // (the mark of a withheld property flows whether the run
        // tracks or not)
        self.omitted |= other.omitted;
        if !tracking() {
            return;
        }
        let Some(theirs) = &other.many else {
            // every origin of theirs is kept by name: each in turn
            for o in &other.known {
                self.insert(*o);
            }
            if other.more > 0 {
                // (a set made by hand, counted and not spanned: its
                // rest is of no known source, so every count of this
                // set is an upper bound from here)
                self.more = self.more.saturating_add(other.more);
                for span in self.spans() {
                    span.exact = false;
                }
            }
            return;
        };
        // The same set, a value combined with itself or with what it
        // was copied from: nothing is added.
        if self
            .many
            .as_ref()
            .is_some_and(|mine| std::sync::Arc::ptr_eq(mine, theirs))
            && self.known == other.known
        {
            return;
        }
        if self.is_empty() {
            let omitted = self.omitted;
            *self = other.clone();
            self.omitted = omitted;
            return;
        }
        // Two sets, one of them past its bound: the spans of each
        // source add up, exactly where the two stand apart in the
        // source and as an upper bound where they may share a data
        // point. Their coordinates are counted with the rest.
        self.more = self
            .more
            .saturating_add(other.coordinates() as u32)
            .saturating_add(other.more);
        if self.query != other.query {
            self.query = None;
        }
        let spans = self.spans();
        for span in theirs.iter() {
            match spans.iter_mut().find(|s| s.source == span.source) {
                Some(mine) => mine.take(span),
                None => spans.push(span.clone()),
            }
        }
    }

    /// The origins' nodes, in first-read order.
    pub fn positions(&self) -> impl Iterator<Item = Position> + '_ {
        self.known.iter().map(|o| o.position)
    }
}

/// A value's provenance: its origin set, and — for a record or a
/// list — one part per field (by field name) or item (by decimal
/// index), so a field keeps its own origins through a record and
/// out again.
/// The parts are shared, never copied: a register holding a list
/// pushed from a sub-pipeline carries a part per item, and every
/// thread of the context clones the register at every command, so
/// a clone of the tree is a reference count, not a walk.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Prov {
    pub origins: Origins,
    pub parts: Parts,
}

/// The parts of a record's or a list's provenance, shared and never
/// copied. A value that is neither has none, and none costs nothing:
/// until 0.78 every provenance held an `Arc` of an empty list, which
/// is an allocation for every value read and every thread made.
/// Reads as a slice (`parts.iter()`, `parts.len()`).
///
/// The rows of a table read whole from nodes are held as the nodes
/// alone ([`Parts::rows`]): a table built as the walk goes holds no
/// record and no thread a row, and its parts cost a node id a row.
/// They are made into parts where they are read as a slice, and one
/// row is read without making the others ([`Parts::item`]).
#[derive(Clone, Debug, Default)]
pub struct Parts(Option<std::sync::Arc<Held>>);

#[derive(Debug)]
enum Held {
    /// A record's fields, by their names.
    Named(Vec<(String, Prov)>),
    /// A list's items, by their decimal index ([`Prov::list`]). Told
    /// apart from a record's fields so that a field read on the
    /// value is known for the column it is ([`Prov::column`]): a
    /// record may name a field `0`.
    Items(Vec<(String, Prov)>),
    /// The rows of a table read whole from nodes, or one column of
    /// them: each part a read at its node of `field`, every property
    /// ([`Field::ALL`]) for a row and the column's for a cell.
    Rows {
        nodes: std::sync::Arc<Vec<Position>>,
        command: u32,
        field: Field,
        made: std::sync::OnceLock<Vec<(String, Prov)>>,
    },
}

impl Clone for Held {
    fn clone(&self) -> Held {
        match self {
            Held::Named(parts) => Held::Named(parts.clone()),
            _ => Held::Items(self.slice().to_vec()),
        }
    }
}

impl Held {
    fn slice(&self) -> &[(String, Prov)] {
        match self {
            Held::Named(parts) | Held::Items(parts) => parts,
            Held::Rows {
                nodes,
                command,
                field,
                made,
            } => made.get_or_init(|| {
                nodes
                    .iter()
                    .enumerate()
                    .map(|(i, node)| (i.to_string(), Prov::read(*node, *command, *field)))
                    .collect()
            }),
        }
    }
}

impl PartialEq for Parts {
    fn eq(&self, other: &Parts) -> bool {
        **self == **other
    }
}

impl Parts {
    /// The parts as given; no parts are no allocation. In a run that
    /// does not track they are kept only where one bears the mark of
    /// a withheld property, which a field read back must still find.
    pub fn new(parts: Vec<(String, Prov)>) -> Parts {
        if parts.is_empty() || (!tracking() && !parts.iter().any(|(_, part)| part.withheld())) {
            Parts(None)
        } else {
            Parts(Some(std::sync::Arc::new(Held::Named(parts))))
        }
    }

    /// The parts of a list, one an item, keyed by the decimal index;
    /// kept under the same rule as [`new`](Self::new).
    pub fn items(parts: Vec<(String, Prov)>) -> Parts {
        if parts.is_empty() || (!tracking() && !parts.iter().any(|(_, part)| part.withheld())) {
            Parts(None)
        } else {
            Parts(Some(std::sync::Arc::new(Held::Items(parts))))
        }
    }

    /// The parts of a table's rows, each a row read whole at its
    /// node at `command` (one value with one origin, every property
    /// of the node: [`Field::ALL`]), in the rows' order.
    pub fn rows(nodes: Vec<Position>, command: u32) -> Parts {
        if nodes.is_empty() || !tracking() {
            Parts(None)
        } else {
            Parts(Some(std::sync::Arc::new(Held::Rows {
                nodes: std::sync::Arc::new(nodes),
                command,
                field: Field::ALL,
                made: std::sync::OnceLock::new(),
            })))
        }
    }

    /// Whether the parts are a list's items or a table's rows, one a
    /// part: a field read on such a value is a column.
    pub fn is_list(&self) -> bool {
        matches!(self.0.as_deref(), Some(Held::Items(_) | Held::Rows { .. }))
    }

    /// How many parts, with none made.
    pub fn len(&self) -> usize {
        match self.0.as_deref() {
            None => 0,
            Some(Held::Named(parts) | Held::Items(parts)) => parts.len(),
            Some(Held::Rows { nodes, .. }) => nodes.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// The part under `key`: a field's by its name, an item's by its
    /// decimal index. A row held as its node is read alone.
    pub fn get(&self, key: &str) -> Option<Prov> {
        match self.0.as_deref()? {
            Held::Named(parts) | Held::Items(parts) => parts
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, part)| part.clone()),
            Held::Rows {
                nodes,
                command,
                field,
                ..
            } => {
                let at: usize = key.parse().ok()?;
                // (the key as an index writes it, and no other text)
                (at.to_string() == key)
                    .then(|| nodes.get(at))
                    .flatten()
                    .map(|node| Prov::read(*node, *command, *field))
            }
        }
    }

    /// The part of the item at `at`, from zero.
    pub fn item(&self, at: usize) -> Option<Prov> {
        match self.0.as_deref()? {
            Held::Rows {
                nodes,
                command,
                field,
                ..
            } => nodes
                .get(at)
                .map(|node| Prov::read(*node, *command, *field)),
            // The part AT the place, a record's field as a list's
            // item: one part a field and one an item, in their
            // order. (The place was looked up as a NAME, its decimal
            // text: right for a list, whose items are keyed so, and
            // for a record the field NAMED by the number, `$_[1]` on
            // `%(a = …; "0" = …)` answering the origins of the
            // second field, or no part at all, and then the whole
            // record's origins for one field. The review of
            // 2026-12-17, evaluation B4.)
            Held::Named(parts) | Held::Items(parts) => parts.get(at).map(|(_, part)| part.clone()),
        }
    }

    /// One more part, the list made this value's own first. In a run
    /// that does not track, a part is kept only where it or one
    /// before it bears the mark of a withheld property.
    pub fn push(&mut self, key: String, part: Prov) {
        if !tracking() && self.0.is_none() && !part.withheld() {
            return;
        }
        let held = std::sync::Arc::make_mut(
            self.0
                .get_or_insert_with(|| std::sync::Arc::new(Held::Named(Vec::new()))),
        );
        if let Held::Rows { .. } = held {
            *held = Held::Items(held.slice().to_vec());
        }
        if let Held::Named(parts) | Held::Items(parts) = held {
            parts.push((key, part));
        }
    }
}

impl std::ops::Deref for Parts {
    type Target = [(String, Prov)];

    fn deref(&self) -> &[(String, Prov)] {
        match &self.0 {
            Some(held) => held.slice(),
            None => &[],
        }
    }
}

impl Prov {
    pub fn at(position: Position, command: u32) -> Prov {
        Prov {
            origins: Origins::at(position, command),
            parts: Default::default(),
        }
    }

    /// A read of the property `field` (none: the node's own value)
    /// at a coordinate.
    pub fn read(position: Position, command: u32, field: Field) -> Prov {
        Prov::leaf(Origins::of(Origin {
            position,
            command,
            field,
        }))
    }

    pub fn leaf(origins: Origins) -> Prov {
        Prov {
            origins,
            parts: Default::default(),
        }
    }

    /// A record's provenance: the union of its parts' origins.
    pub fn record(parts: Vec<(String, Prov)>) -> Prov {
        let mut origins = Origins::default();
        for (_, p) in &parts {
            origins.union(&p.origins);
        }
        Prov {
            origins,
            parts: Parts::new(parts),
        }
    }

    /// A list's provenance: parts keyed by decimal index.
    pub fn list(items: Vec<Prov>) -> Prov {
        let mut origins = Origins::default();
        for p in &items {
            origins.union(&p.origins);
        }
        Prov {
            origins,
            parts: Parts::items(
                items
                    .into_iter()
                    .enumerate()
                    .map(|(i, p)| (i.to_string(), p))
                    .collect(),
            ),
        }
    }

    /// The part of this value for its field `name`: its own part
    /// where it keeps one; the node's property where the value is a
    /// row read whole at its node (one origin, every property of the
    /// node); else the value's origins, which do not tell the field
    /// apart. A row of a table with no header is a list, and its
    /// column goes by the ordinal, from one.
    pub fn field(&self, name: &str) -> Prov {
        if self.parts.is_list() {
            return name
                .parse::<usize>()
                .ok()
                .and_then(|j| self.parts.item(j.checked_sub(1)?))
                .unwrap_or_else(|| self.flat());
        }
        if let Some(part) = self.parts.get(name) {
            return part;
        }
        if let ([row], 0, true) = (
            self.origins.known.as_slice(),
            self.origins.more,
            self.parts.is_empty(),
        ) && row.field.is_all()
        {
            return Prov::read(row.position, row.command, Field::of(name));
        }
        self.flat()
    }

    /// The column `name` of a value whose parts are a table's rows
    /// or a list's items: a list with a part a row, the row's own
    /// part for the field ([`field`](Self::field)), so that a cell
    /// picked out of the column, or the one a reduction hands back,
    /// answers its own origin and no other row's (the user's ruling
    /// of 2026-11-28, "a pick keeps its own origins"; lang's finding
    /// P2 of 2026-12-07: a column answered every row of its table).
    /// The rows of a table read whole from nodes stay nodes: the
    /// column is the same nodes read for one property, and no part
    /// is made until one is asked. `None` where the parts are no
    /// rows and no items.
    pub fn column(&self, name: &str) -> Option<Prov> {
        match self.parts.0.as_deref()? {
            Held::Rows {
                nodes,
                command,
                field,
                ..
            } if field.is_all() => {
                let field = Field::of(name);
                Some(Prov {
                    origins: self.origins.narrowed(field),
                    parts: Parts(Some(std::sync::Arc::new(Held::Rows {
                        nodes: std::sync::Arc::clone(nodes),
                        command: *command,
                        field,
                        made: std::sync::OnceLock::new(),
                    }))),
                })
            }
            Held::Items(rows) => Some(Prov::list(
                rows.iter().map(|(_, row)| row.field(name)).collect(),
            )),
            _ => None,
        }
    }

    /// The parts at `places` (from zero), in that order, of a value
    /// whose parts are a table's rows or a list's items: what a
    /// selection keeps, each kept part with its own origins and no
    /// other row's. Rows held as their nodes stay nodes.
    pub fn picked(&self, places: &[usize]) -> Prov {
        match self.parts.0.as_deref() {
            Some(Held::Rows {
                nodes,
                command,
                field,
                ..
            }) => {
                let kept: Vec<Position> = places
                    .iter()
                    .filter_map(|at| nodes.get(*at).copied())
                    .collect();
                let mut origins = Origins::default();
                for node in &kept {
                    // (a row is named as its node, as the table's own
                    // origins name it; a cell with its property)
                    origins.insert(match field.is_all() {
                        true => Origin::at(*node, *command),
                        false => Origin {
                            position: *node,
                            command: *command,
                            field: *field,
                        },
                    });
                }
                origins.omitted |= self.origins.omitted;
                Prov {
                    origins,
                    parts: match kept.is_empty() {
                        true => Parts(None),
                        false => Parts(Some(std::sync::Arc::new(Held::Rows {
                            nodes: std::sync::Arc::new(kept),
                            command: *command,
                            field: *field,
                            made: std::sync::OnceLock::new(),
                        }))),
                    },
                }
            }
            _ => Prov::list(places.iter().map(|at| self.item(*at)).collect()),
        }
    }

    /// The named part, else the whole (a value read as one).
    pub fn part(&self, key: &str) -> Prov {
        self.parts
            .get(key)
            .unwrap_or_else(|| Prov::leaf(self.origins.clone()))
    }

    pub fn item(&self, i: usize) -> Prov {
        self.parts
            .item(i)
            .unwrap_or_else(|| Prov::leaf(self.origins.clone()))
    }

    /// The origins alone, parts dropped.
    pub fn flat(&self) -> Prov {
        Prov::leaf(self.origins.clone())
    }

    /// Whether the value, or a part of it, came from a property the
    /// source withheld.
    pub(crate) fn withheld(&self) -> bool {
        self.origins.omitted || self.parts.iter().any(|(_, part)| part.withheld())
    }

    /// The value of an aggregate at the top level of a query: where
    /// it stands for many, its origins hold the text of the query
    /// before the aggregate (`text`, made when it is first wanted),
    /// which returns the data points when it is run. A part that
    /// stands for many holds it too.
    pub(crate) fn stamp_query(&mut self, text: &mut dyn FnMut() -> Option<std::sync::Arc<str>>) {
        if self.origins.many.is_some() && self.origins.query.is_none() {
            self.origins.query = text();
        }
        if self.parts.iter().any(|(_, part)| part.wants_query()) {
            let mut parts = self.parts.to_vec();
            for (_, part) in &mut parts {
                part.stamp_query(text);
            }
            self.parts = Parts::new(parts);
        }
    }

    fn wants_query(&self) -> bool {
        (self.origins.many.is_some() && self.origins.query.is_none())
            || self.parts.iter().any(|(_, part)| part.wants_query())
    }
}
