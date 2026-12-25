//! The provenance layer of a run (spec: The Provenance Layer; the
//! user's rulings of 2026-12-05, D26 to D29, AS109, AS111).
//!
//! Where a host asks for it, evaluating a query yields a third thing
//! beside its result and its diagnostics: for each scalar of each
//! result the list of the entries of that scalar's provenance, in
//! the shape of the answer. A field of a record has its own list, an
//! item of a list its own, at whatever depth. It is a list whatever
//! the number of its entries, and empty for a value that has no
//! origin, so a reader meets one shape.
//!
//! The layer is made from a run's traced results
//! ([`crate::Traced`]), which the traced door hands: each value with
//! the tree of its provenance. How it is shown is the host's own: a
//! line a field under each result ([`Layer::lines`], and
//! [`Layer::printed`] as a terminal sets them), one document beside
//! the answer ([`Layer::value`]), data in a host language.

use super::*;
use crate::thread::prov::{Field, Prov};

/// The provenance of one result, in the result's shape.
#[derive(Debug, Clone, PartialEq)]
pub enum Layer {
    /// A scalar, or a value whose parts are not known apart (a list
    /// or a table that a command computed as a whole): its list of
    /// entries, empty for a value that has no origin.
    Entries(Vec<Provenance>),
    /// A record: the layer of each field, in the record's order.
    Record(Vec<(String, Layer)>),
    /// A list, or the rows of a table: the layer of each item.
    List(Vec<Layer>),
}

impl Layer {
    /// The layer with the place left out of every entry: a layer of
    /// digests alone, which a run that asks for a digest and for no
    /// provenance writes (the user's words of 2026-12-23: "digests
    /// and provenance-strictly-speaking (source/mount + locator +
    /// dpid) are different layers", and "whether it's digest-only or
    /// not, it goes in the same layer"). An entry keeps its instant
    /// and its digests. The source, the path, the property, the
    /// identifier and the claim go. An entry that stands for many
    /// keeps its count, whether the count is an upper bound, and its
    /// query (the user's ruling of 2026-12-23 on L124: the count is
    /// no place of the source, and "is always kept"): it has no
    /// digest, and its line reads `×12`.
    pub fn digests_alone(self) -> Layer {
        match self {
            Layer::Entries(entries) => Layer::Entries(
                entries
                    .into_iter()
                    .map(|e| Provenance {
                        instant: e.instant,
                        instant_from: e.instant_from,
                        node_digest: e.node_digest,
                        ancestry_digest: e.ancestry_digest,
                        subtree_digest: e.subtree_digest,
                        count: e.count,
                        at_most: e.at_most,
                        query: e.query,
                        ..Provenance::default()
                    })
                    .collect(),
            ),
            Layer::Record(fields) => Layer::Record(
                fields
                    .into_iter()
                    .map(|(name, layer)| (name, layer.digests_alone()))
                    .collect(),
            ),
            Layer::List(items) => {
                Layer::List(items.into_iter().map(Layer::digests_alone).collect())
            }
        }
    }
}

/// What a run that asks for a digest is told where a value of its
/// results stands for more origins than it keeps (`ORIGINS_BOUND`;
/// the user's ruling of 2026-12-23 on L124, "(b)"): the value's entry
/// is then a count and bears no digest, and the bound's switch keeps
/// every origin, each with its digest. One line for the layers of a
/// run, naming the first such entry's count. None where no digest is
/// asked, and none where every entry is of one datum. A host tells
/// it with the run's other lines, where it shows or writes a
/// provenance layer: a plain run makes no layer and is told nothing,
/// whatever a query of it reads by a key.
pub fn origins_bound(layers: &[Layer], asked: crate::EntryDigests) -> Option<crate::Diagnostic> {
    if !asked.any() {
        return None;
    }
    let many = layers
        .iter()
        .flat_map(Layer::entries)
        .find(|e| e.count.is_some())?;
    let count = many.count.unwrap_or_default();
    // (the line stands at the first digest asked for)
    let switch = if asked.node {
        "--node-digest"
    } else if asked.ancestry {
        "--ancestry-digest"
    } else {
        "--subtree-digest"
    };
    let bound = if many.at_most == Some(true) {
        format!("at most {count}")
    } else {
        count.to_string()
    };
    Some(crate::Diagnostic::warning(
        crate::diagnostic::ORIGINS_BOUND,
        switch,
        format!(
            "a value of the results was read from {bound} data points, more origins than it \
             keeps: its entry is their count and bears no digest; --origins=all keeps every \
             origin, each with its digest"
        ),
    ))
}

/// The layer of one traced result: of a node result its own entry,
/// of a value the lists of its provenance in the value's shape. A
/// node made from a value, as a model elevates one, answers the
/// entries of that value's origins ([`node_entries`]).
/// Every entry of one datum bears the ancestry digest of its node
/// (spec: Digests, "The ancestry digest is the one that a provenance
/// carries").
///
/// A host that makes the layers of a run's results makes them
/// together ([`provenance_layers`]): the digest of a node that
/// several results share, the root of a source first of all, is
/// then taken once.
pub fn provenance_layer(adapter: &impl ArborAdapter, row: &Traced) -> Layer {
    after_a_run(|| match &row.topic {
        None => Layer::Entries(node_entries(adapter, row.node)),
        Some(value) => layer_of(adapter, value, &row.prov),
    })
}

/// The layers of a run's traced results, one for each in their order
/// ([`provenance_layer`]), made as one reading: the ancestry digest
/// that every entry bears is one hash for each node on the path to
/// its source's root, and each node's is taken once for the whole of
/// the results, as a run takes it once. Nothing of it is kept when
/// the layers are made.
///
/// Beside them, what the reading tells of a node that has no digest
/// (`NO_DIGEST`): the run has ended and its lines are taken, so the
/// host tells this one with them. An entry of such a node has no
/// digest.
pub fn provenance_layers(
    adapter: &impl ArborAdapter,
    rows: &[Traced],
) -> (Vec<Layer>, Option<crate::Diagnostic>) {
    reading(|| {
        rows.iter()
            .map(|row| provenance_layer(adapter, row))
            .collect()
    })
}

/// The digests of each of `nodes` that `digests` names, in the nodes'
/// order, as an entry writes them after its other parts, each after
/// its mark (`*`, `**`, `***`; [`Provenance::canonical`]), made as
/// one reading ([`provenance_layers`]): for a host that writes the
/// digests itself, on the lines of an export. The empty text for a
/// node that has none of them, with what the reading tells of it.
pub fn digests_written(
    adapter: &impl ArborAdapter,
    nodes: &[NodeId],
    digests: crate::EntryDigests,
) -> (Vec<String>, Option<crate::Diagnostic>) {
    reading(|| {
        nodes
            .iter()
            .map(|node| {
                let mut out = String::new();
                for (asked, mark, digest) in [
                    (
                        digests.node,
                        "*",
                        super::digest::node_digest as fn(&_, NodeId) -> Option<String>,
                    ),
                    (digests.ancestry, "**", super::digest::ancestry_digest),
                    (digests.subtree, "***", super::digest::subtree_digest),
                ] {
                    if asked && let Some(digest) = digest(adapter, *node) {
                        out.push_str(mark);
                        out.push_str(&digest);
                    }
                }
                out
            })
            .collect()
    })
}

/// The ancestry digest of each of `nodes`, in their order, as it is
/// written, made as one reading ([`provenance_layers`]): for a host
/// that writes the digests itself, on the lines of an export. None
/// for a node that has none, with what the reading tells of it.
pub fn ancestry_digests(
    adapter: &impl ArborAdapter,
    nodes: &[NodeId],
) -> (Vec<Option<String>>, Option<crate::Diagnostic>) {
    reading(|| {
        nodes
            .iter()
            .map(|node| super::digest::ancestry_digest(adapter, *node))
            .collect()
    })
}

/// The subtree digest of the root of each source of the arbor (spec:
/// Digests; the user's words of 2026-12-22, "How about simply
/// --subtree-digest?"): a pair for each mount under its name, in the
/// order the mounts were given, and for an apex mount one pair under
/// the name the run gives its source ([`crate::Run::apex_source`]),
/// as the table of mounts names it, the empty name where the run
/// gave none. The digest of a
/// source's root is the same under a name as mounted alone. None for
/// a source that has none, with what the reading tells of it.
///
/// It is taken over every node of the source: a host asks for it
/// where it was asked.
pub fn source_subtree_digests(
    adapter: &impl ArborAdapter,
) -> (Vec<(String, Option<String>)>, Option<crate::Diagnostic>) {
    reading(|| {
        let root = adapter.root();
        match adapter.mount_names() {
            None => vec![(
                run_option(|o| o.apex_source.clone()).unwrap_or_default(),
                super::digest::subtree_digest(adapter, root),
            )],
            Some(names) => {
                let mounted = adapter.children(root);
                names
                    .into_iter()
                    .map(|name| {
                        let at = mounted
                            .iter()
                            .copied()
                            .find(|node| adapter.name(*node).as_deref() == Some(name.as_str()));
                        let digest =
                            at.and_then(|node| super::digest::subtree_digest(adapter, node));
                        (name, digest)
                    })
                    .collect()
            }
        }
    })
}

/// One reading of an ended run's results that takes digests
/// ([`after_a_run`]), and what it told of a node that has none: the
/// line is taken out of the ended run's record, where nothing would
/// tell it, and handed to the host. Inside a run the line is the
/// run's own to tell and stays with it.
fn reading<R>(f: impl FnOnce() -> R) -> (R, Option<crate::Diagnostic>) {
    after_a_run(|| {
        let result = f();
        if in_a_run() {
            return (result, None);
        }
        let told = std::cell::RefCell::new(None);
        crate::value::ambient::retract_diagnostics(|d| {
            let no_digest = d.code == crate::diagnostic::NO_DIGEST;
            if no_digest {
                told.borrow_mut().get_or_insert_with(|| d.clone());
            }
            no_digest
        });
        (result, told.into_inner())
    })
}

/// The row read whole behind a value's provenance, where it is one:
/// one origin and no part, every property of its node.
fn whole_row(prov: &Prov) -> Option<crate::Origin> {
    match (prov.origins.known.as_slice(), prov.origins.more) {
        ([row], 0) if prov.parts.is_empty() && row.field.is_all() => Some(*row),
        _ => None,
    }
}

fn layer_of(adapter: &impl ArborAdapter, value: &Value, prov: &Prov) -> Layer {
    match value {
        // A row read whole is one value with one origin: each field
        // of it is the node's property of that name.
        Value::Record(fields) if !fields.is_empty() && whole_row(prov).is_some() => {
            let row = whole_row(prov).expect("checked by the guard");
            Layer::Record(
                fields
                    .iter()
                    .map(|(name, v)| {
                        let read = Prov::read(row.position, row.command, Field::of(name));
                        (name.clone(), layer_of(adapter, v, &read))
                    })
                    .collect(),
            )
        }
        // A record that keeps a part for each field. (A field with
        // no part of its own answers the record's, as the field's own
        // provenance key does.)
        Value::Record(fields) if !fields.is_empty() && !prov.parts.is_empty() => Layer::Record(
            fields
                .iter()
                .map(|(name, v)| (name.clone(), layer_of(adapter, v, &prov.part(name))))
                .collect(),
        ),
        // A list that keeps a part for each item.
        Value::List(items) if !items.is_empty() && prov.parts.len() == items.len() => Layer::List(
            items
                .iter()
                .enumerate()
                .map(|(i, v)| layer_of(adapter, v, &prov.item(i)))
                .collect(),
        ),
        // A table whose cells were each read, folded from records or
        // rows: a part for each row, and in it one for each cell.
        Value::Table(t) if t.n_rows() > 0 && prov.parts.len() == t.n_rows() => {
            match t.rows_value() {
                Value::List(rows) => Layer::List(
                    rows.iter()
                        .enumerate()
                        .map(|(i, row)| layer_of(adapter, row, &prov.item(i)))
                        .collect(),
                ),
                _ => Layer::Entries(origin_entries(adapter, &prov.origins, entry_digests()).0),
            }
        }
        // A scalar, and a value that a command computed as a whole:
        // one list, the value's.
        _ => Layer::Entries(origin_entries(adapter, &prov.origins, entry_digests()).0),
    }
}

impl Layer {
    /// The layer as a value, for a host that hands it as data or
    /// writes it as a document: a list of entry records where the
    /// answer has a scalar, a record where it has a record, a list
    /// where it has a list. An entry is the record of the
    /// specification, `%(source; path; field; instant; instant-from;
    /// dpid; ancestry-digest; claim; count; at-most; query)`.
    pub fn value(&self) -> Value {
        match self {
            Layer::Entries(entries) => Value::list(entries.iter().map(prov_record).collect()),
            Layer::Record(fields) => Value::record(
                fields
                    .iter()
                    .map(|(name, layer)| (name.clone(), layer.value()))
                    .collect(),
            ),
            Layer::List(items) => Value::list(items.iter().map(Layer::value).collect()),
        }
    }

    /// The layer in the shape of the answer it describes (the user's
    /// ruling of 2026-12-07, AS129): every place of `value` holds the
    /// provenance of the value at that place, a list of entry
    /// records. A part of something that a command computed as a
    /// whole, a cell of such a table or an item of such a list,
    /// answers the whole's list at its own place: which part came
    /// from where is not known, and a part read back in a query
    /// answers the same. So the provenance is read by the query that
    /// reads the data, `:target` of row two in both.
    ///
    /// [`value`](Self::value) is the layer as it is kept, with one
    /// list for such a whole.
    pub fn in_shape_of(&self, value: &Value) -> Value {
        self.shaped(value, &|entries| {
            Value::list(entries.iter().map(prov_record).collect())
        })
    }

    /// [`in_shape_of`](Self::in_shape_of) for a format whose cells
    /// are texts (CSV, a drawn table): every place of `value` holds
    /// the PROVENANCE STRING of the value at that place, what
    /// `:%provenance:text`
    /// of it answers, `?/lib/books/2::title#books/2##sha256:…`, and
    /// null where the value has no origin. The answer's file and
    /// this one then have one header and one row for one row.
    pub fn lines_in_shape_of(&self, value: &Value) -> Value {
        self.shaped(value, &|entries| {
            Provenance::canonical_list(entries).map_or(Value::Null, Value::Str)
        })
    }

    /// The answer's shape with `at_place` of the entries at each
    /// scalar's place.
    fn shaped(&self, value: &Value, at_place: &dyn Fn(&[Provenance]) -> Value) -> Value {
        match (self, value) {
            (Layer::Record(layers), Value::Record(fields)) => Value::record(
                fields
                    .iter()
                    .map(|(name, v)| {
                        let shaped = match layers.iter().find(|(n, _)| n == name) {
                            Some((_, layer)) => layer.shaped(v, at_place),
                            None => Layer::Entries(Vec::new()).shaped(v, at_place),
                        };
                        (name.clone(), shaped)
                    })
                    .collect(),
            ),
            (Layer::List(layers), Value::List(items)) if layers.len() == items.len() => {
                Value::list(
                    layers
                        .iter()
                        .zip(items.iter())
                        .map(|(layer, v)| layer.shaped(v, at_place))
                        .collect(),
                )
            }
            // a table: its rows, as a list of records
            (_, Value::Table(t)) => self.shaped(&t.rows_value(), at_place),
            // a whole with one list: each part answers it
            (Layer::Entries(_), Value::Record(fields)) if !fields.is_empty() => Value::record(
                fields
                    .iter()
                    .map(|(name, v)| (name.clone(), self.shaped(v, at_place)))
                    .collect(),
            ),
            (Layer::Entries(_), Value::List(items)) if !items.is_empty() => {
                Value::list(items.iter().map(|v| self.shaped(v, at_place)).collect())
            }
            // a scalar's place
            (Layer::Entries(entries), _) => at_place(entries),
            // a shape the layer does not have: every entry it holds,
            // at the one place there is
            _ => at_place(&self.entries()),
        }
    }

    /// Every entry the layer holds, each once, in the layer's order.
    fn entries(&self) -> Vec<Provenance> {
        fn gather(layer: &Layer, out: &mut Vec<Provenance>) {
            match layer {
                Layer::Entries(entries) => {
                    for e in entries {
                        if !out.contains(e) {
                            out.push(e.clone());
                        }
                    }
                }
                Layer::Record(fields) => fields.iter().for_each(|(_, l)| gather(l, out)),
                Layer::List(items) => items.iter().for_each(|l| gather(l, out)),
            }
        }
        let mut out = Vec::new();
        gather(self, &mut out);
        out
    }

    /// The layer as lines, one for each list of entries: where in
    /// the result the list stands (a field's name, an item's ordinal
    /// in brackets, the two joined as a query reads them, `in:year`,
    /// `tags[2]`; empty for a result that is one scalar), and the
    /// line of the entries, the locators joined by `;`, empty for a
    /// value that has no origin.
    pub fn lines(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        self.lines_under(String::new(), &mut out);
        out
    }

    /// The lines a terminal shows under a result: one for each list
    /// of entries, indented by four spaces, the places in the result
    /// set to one width and the locators after them. A value with no
    /// origin has its place and nothing after it, and no line ends in
    /// a space: a result that is one scalar with no origin has an
    /// empty line under it.
    pub fn printed(&self) -> Vec<String> {
        let lines = self.lines();
        let width = lines
            .iter()
            .map(|(at, _)| at.chars().count())
            .max()
            .unwrap_or(0);
        lines
            .into_iter()
            .map(|(at, line)| {
                let text = match (at.is_empty(), line.is_empty()) {
                    (true, _) => line,
                    (false, true) => at,
                    (false, false) => {
                        let pad = width - at.chars().count();
                        format!("{at}{}  {line}", " ".repeat(pad))
                    }
                };
                format!("    {text}").trim_end().to_string()
            })
            .collect()
    }

    fn lines_under(&self, at: String, out: &mut Vec<(String, String)>) {
        match self {
            Layer::Entries(entries) => {
                let line = Provenance::canonical_list(entries)
                    .map(|line| line.trim_start_matches('?').to_string())
                    .unwrap_or_default();
                out.push((at, line));
            }
            Layer::Record(fields) => {
                for (name, layer) in fields {
                    let name = crate::syntax::unparse::written_name(name);
                    let under = if at.is_empty() {
                        name
                    } else {
                        format!("{at}:{name}")
                    };
                    layer.lines_under(under, out);
                }
            }
            Layer::List(items) => {
                for (i, layer) in items.iter().enumerate() {
                    layer.lines_under(format!("{at}[{}]", i + 1), out);
                }
            }
        }
    }
}

#[cfg(test)]
mod shape {
    use super::*;

    fn read(path: &str, field: &str) -> Provenance {
        Provenance {
            path: Some(path.to_string()),
            field: Some(field.to_string()),
            ..Provenance::default()
        }
    }

    /// A record with a part for each field: each place has its own,
    /// and a field read from nothing has an empty list, or no line.
    #[test]
    fn a_record_in_its_shape() {
        let layer = Layer::Record(vec![
            (
                "t".to_string(),
                Layer::Entries(vec![read("/row[1]", "title")]),
            ),
            ("n".to_string(), Layer::Entries(Vec::new())),
        ]);
        let value = Value::record(vec![
            ("t".to_string(), Value::Str("The Iliad".to_string())),
            ("n".to_string(), Value::Int(1)),
        ]);
        assert_eq!(
            layer.lines_in_shape_of(&value),
            Value::record(vec![
                ("t".to_string(), Value::Str("?/row[1]::title".to_string())),
                ("n".to_string(), Value::Null),
            ])
        );
        assert_eq!(
            layer.in_shape_of(&value),
            Value::record(vec![
                (
                    "t".to_string(),
                    Value::list(vec![prov_record(&read("/row[1]", "title"))])
                ),
                ("n".to_string(), Value::list(Vec::new())),
            ])
        );
    }

    /// A whole with one list: every cell of every row answers it
    /// (ruling AS129).
    #[test]
    fn every_part_of_a_whole_answers_the_wholes_list() {
        let layer = Layer::Entries(vec![read("/a", "x"), read("/b", "x")]);
        let row = |s: &str, t: &str| {
            Value::record(vec![
                ("source".to_string(), Value::Str(s.to_string())),
                ("target".to_string(), Value::Str(t.to_string())),
            ])
        };
        let rows = Value::list(vec![row("a", "b"), row("b", "a")]);
        let line = || Value::Str("?/a::x;/b::x".to_string());
        let lined = || {
            Value::record(vec![
                ("source".to_string(), line()),
                ("target".to_string(), line()),
            ])
        };
        assert_eq!(
            layer.lines_in_shape_of(&rows),
            Value::list(vec![lined(), lined()])
        );
        // a list of scalars: each item the list's line
        let items = Value::list(vec![Value::Int(3), Value::Int(1)]);
        assert_eq!(
            layer.lines_in_shape_of(&items),
            Value::list(vec![line(), line()])
        );
        // and a scalar has the one place
        assert_eq!(layer.lines_in_shape_of(&Value::Int(4)), line());
    }
}

#[cfg(test)]
mod digests {
    use super::*;
    use std::cell::RefCell;

    /// A shelf of works made by hand: node 0 the root, which holds
    /// the shelf's place, and a work under it for each title, named
    /// by it. It counts the times each node's record is listed,
    /// which a node digest does once and nothing else in these runs
    /// does.
    struct Shelf {
        titles: Vec<&'static str>,
        listed: RefCell<HashMap<u64, usize>>,
        /// A work whose record holds its own node: it has no digest.
        back: Option<u64>,
    }

    impl Shelf {
        fn of(titles: &[&'static str]) -> Shelf {
            Shelf {
                titles: titles.to_vec(),
                listed: RefCell::new(HashMap::new()),
                back: None,
            }
        }

        /// The times each node's record was listed since the last
        /// asking, by node, in the nodes' order.
        fn listed(&self) -> Vec<(u64, usize)> {
            let mut listed: Vec<(u64, usize)> = self.listed.borrow_mut().drain().collect();
            listed.sort();
            listed
        }

        fn values(&self, q: &str) -> Vec<Value> {
            match crate::run(q, self).expect("an answer") {
                QueryResult::Values(values) => values,
                QueryResult::Nodes(_) => panic!("{q}: nodes"),
            }
        }

        fn traced(&self, q: &str) -> Vec<Traced> {
            self.traced_asking(q, crate::EntryDigests::default())
        }

        /// The traced run of a host that asks for `digests` with
        /// each entry.
        fn traced_asking(&self, q: &str, digests: crate::EntryDigests) -> Vec<Traced> {
            crate::Query::parse(q, self)
                .expect("a query")
                .run_traced_prov(
                    self,
                    &crate::Run {
                        entry_digests: digests,
                        ..crate::Run::ambient()
                    },
                )
                .expect("an answer")
        }

        /// The values of a run that asks for `digests` with each
        /// entry.
        fn values_asking(&self, q: &str, digests: crate::EntryDigests) -> Vec<Value> {
            let run = crate::Run {
                entry_digests: digests,
                ..crate::Run::ambient()
            };
            match crate::Query::parse(q, self)
                .expect("a query")
                .run(self, &run)
                .expect("an answer")
                .result
            {
                QueryResult::Values(values) => values,
                QueryResult::Nodes(_) => panic!("{q}: nodes"),
            }
        }

        /// What `:ancestry-digest` answers on the nodes of `path`.
        fn ancestry(&self, path: &str) -> Vec<Option<String>> {
            self.values(&format!("{path} | :ancestry-digest"))
                .into_iter()
                .map(|v| match v {
                    Value::Str(digest) => Some(digest),
                    _ => None,
                })
                .collect()
        }
    }

    impl ArborAdapter for Shelf {
        fn root(&self) -> NodeId {
            NodeId(0)
        }
        fn children(&self, node: NodeId) -> Vec<NodeId> {
            match node.0 {
                0 => (1..=self.titles.len() as u64).map(NodeId).collect(),
                _ => Vec::new(),
            }
        }
        fn name(&self, node: NodeId) -> Option<String> {
            (node.0 > 0).then(|| self.titles[node.0 as usize - 1].to_lowercase())
        }
        fn parent(&self, node: NodeId) -> Option<NodeId> {
            (node.0 > 0).then_some(NodeId(0))
        }
        fn property_names(&self, node: NodeId) -> Vec<String> {
            *self.listed.borrow_mut().entry(node.0).or_default() += 1;
            self.properties(node).into_iter().map(|(k, _)| k).collect()
        }
        fn property(&self, node: NodeId, name: &str) -> Option<Value> {
            self.properties(node)
                .into_iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v)
        }
        fn properties(&self, node: NodeId) -> Vec<(String, Value)> {
            if node.0 == 0 {
                return vec![("place".to_string(), Value::Str("Alexandria".to_string()))];
            }
            let title = self.titles[node.0 as usize - 1];
            let mut properties = vec![("title".to_string(), Value::Str(title.to_string()))];
            if self.back == Some(node.0) {
                properties.push((
                    "itself".to_string(),
                    Value::Node(crate::value::NodeRef::new(node.0, "/itself")),
                ));
            }
            properties
        }
    }

    const ANCESTRY: crate::EntryDigests = crate::EntryDigests {
        node: false,
        ancestry: true,
        subtree: false,
    };

    /// Where the run asks for it, every entry of a layer bears the
    /// ancestry digest of its node, the one `:ancestry-digest`
    /// answers there, and the layers of a run's results are one
    /// reading: the root's record, which stands in every chain, is
    /// taken once. A run that asks for no digest has a layer with
    /// none and lists no record for one.
    #[test]
    fn every_entry_bears_its_nodes_digest_taken_once() {
        let shelf = Shelf::of(&["Iliad", "Odyssey", "Histories"]);
        let digests = shelf.ancestry("/*");
        assert_eq!(digests.len(), 3);
        assert!(digests.iter().all(Option::is_some), "{digests:?}");
        // (three chains in one run: the root once, each work once)
        assert_eq!(shelf.listed(), [(0, 1), (1, 1), (2, 1), (3, 1)]);
        // the layer of a run that asks for provenance alone: no
        // digest in it, and no record listed for one
        let rows = shelf.traced("/*::title");
        let (layers, told) = provenance_layers(&shelf, &rows);
        assert_eq!(told, None);
        assert_eq!(shelf.listed(), []);
        assert_eq!(
            layers.iter().map(Layer::lines).collect::<Vec<_>>(),
            [
                [(String::new(), "/iliad::title".to_string())],
                [(String::new(), "/odyssey::title".to_string())],
                [(String::new(), "/histories::title".to_string())],
            ]
        );
        // a run that tracks its values' origins takes no digest, and
        // its layer takes the one that the run asked for
        let rows = shelf.traced_asking("/*::title", ANCESTRY);
        assert_eq!(shelf.listed(), []);
        let (layers, told) = provenance_layers(&shelf, &rows);
        assert_eq!(told, None);
        assert_eq!(shelf.listed(), [(0, 1), (1, 1), (2, 1), (3, 1)]);
        for (i, layer) in layers.iter().enumerate() {
            let Layer::Entries(entries) = layer else {
                panic!("{layer:?}")
            };
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].field.as_deref(), Some("title"));
            assert_eq!(entries[0].ancestry_digest, digests[i]);
            assert_eq!(
                layer.lines(),
                [(
                    String::new(),
                    format!(
                        "/{}::title**{}",
                        shelf.titles[i].to_lowercase(),
                        digests[i].as_deref().unwrap()
                    )
                )]
            );
            // the same layer with the place left out: digests alone
            assert_eq!(
                layer.clone().digests_alone().lines(),
                [(
                    String::new(),
                    format!("**{}", digests[i].as_deref().unwrap())
                )]
            );
        }
        // a node result: its own entry, with no property
        let rows = shelf.traced_asking("/odyssey", ANCESTRY);
        let (layers, _) = provenance_layers(&shelf, &rows);
        assert_eq!(
            layers[0].lines(),
            [(
                String::new(),
                format!("/odyssey**{}", digests[1].as_deref().unwrap())
            )]
        );
        // the three, each after its mark, in the order node,
        // ancestry, subtree
        let all = crate::EntryDigests {
            node: true,
            ancestry: true,
            subtree: true,
        };
        let rows = shelf.traced_asking("/odyssey", all);
        let (layers, _) = provenance_layers(&shelf, &rows);
        let one = |key: &str| match &shelf.values(&format!("/odyssey | :{key}"))[..] {
            [Value::Str(digest)] => digest.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            layers[0].lines(),
            [(
                String::new(),
                format!(
                    "/odyssey*{}**{}***{}",
                    one("node-digest"),
                    one("ancestry-digest"),
                    one("subtree-digest")
                )
            )]
        );
        // (a work with no child: one digest for its node and for its
        // subtree)
        assert_eq!(one("node-digest"), one("subtree-digest"));
        // the digests of an export's lines, and of a source's root
        shelf.listed();
        let (taken, told) = ancestry_digests(&shelf, &[NodeId(3), NodeId(1), NodeId(3)]);
        assert_eq!(
            taken,
            [digests[2].clone(), digests[0].clone(), digests[2].clone()]
        );
        assert_eq!(told, None);
        assert_eq!(shelf.listed(), [(0, 1), (1, 1), (3, 1)]);
        let (roots, told) = source_subtree_digests(&shelf);
        assert_eq!(told, None);
        assert_eq!(
            roots,
            [(
                String::new(),
                match &shelf.values("^ | :subtree-digest")[..] {
                    [Value::Str(digest)] => Some(digest.clone()),
                    other => panic!("{other:?}"),
                }
            )]
        );
    }

    /// Nothing asked pays nothing: a read of a property, of one
    /// component of a node's provenance, and of the provenance
    /// string and its record forms in a run that asks for no digest,
    /// takes none (the user's ruling of 2026-12-23: "--prov writes no
    /// digest"). In a run that asks for one the string and the
    /// record forms take the node's.
    #[test]
    fn a_run_that_asks_no_provenance_takes_no_digest() {
        let shelf = Shelf::of(&["Iliad", "Odyssey"]);
        for q in [
            "/*::title",
            "/* | :path",
            "/* | :source",
            "/* | :instant",
            "/* | :dpid",
            "/* | :claim",
            "/* | .t(::title) | $.t:%origin:id",
            "/* | :provenance",
            "/* | :%provenance:ancestry-digest",
            "/* | :@provenance",
            "/* | .t(::title) | $.t:%provenance:text",
            "/* | .t(::title) | $.t:%provenance:path",
        ] {
            shelf.values(q);
            assert_eq!(shelf.listed(), [], "{q}");
        }
        // (the digest of the record is null where the run asked for
        // none, and the node's own key answers it all the same)
        assert_eq!(
            shelf.values("/iliad | :%provenance:ancestry-digest"),
            [Value::Null]
        );
        assert_eq!(shelf.listed(), []);
        assert!(shelf.ancestry("/iliad")[0].is_some());
        shelf.listed();
        for q in [
            "/* | :provenance",
            "/* | :%provenance:ancestry-digest",
            "/* | :@provenance",
            "/* | .t(::title) | $.t:%provenance:text",
        ] {
            shelf.values_asking(q, ANCESTRY);
            assert_eq!(shelf.listed(), [(0, 1), (1, 1), (2, 1)], "{q}");
        }
        assert_eq!(
            shelf.values_asking("/iliad | :%provenance:ancestry-digest", ANCESTRY),
            [Value::Str(shelf.ancestry("/iliad")[0].clone().unwrap())]
        );
        shelf.listed();
        // one component of a value's provenance, by its key: the
        // record is made whole in a run that asks for a digest, and
        // the digest with it
        shelf.values_asking("/* | .t(::title) | $.t:%provenance:path", ANCESTRY);
        assert_eq!(shelf.listed(), [(0, 1), (1, 1), (2, 1)]);
    }

    /// A node that has no digest: its entry bears none, and the
    /// reading hands the host the line that a run would tell
    /// (`NO_DIGEST`), the run having ended.
    #[test]
    fn a_node_with_no_digest_is_told_by_the_reading() {
        let mut shelf = Shelf::of(&["Iliad", "Odyssey"]);
        shelf.back = Some(2);
        let rows = shelf.traced_asking("/*::title", ANCESTRY);
        let (layers, told) = provenance_layers(&shelf, &rows);
        let told = told.expect("the line of the node that has no digest");
        assert_eq!(told.code, crate::diagnostic::NO_DIGEST);
        assert!(
            told.message
                .starts_with("no digest of /odyssey: its property 'itself' holds a node"),
            "{}",
            told.message
        );
        let digest_of = |layer: &Layer| match layer {
            Layer::Entries(entries) => entries[0].ancestry_digest.clone(),
            other => panic!("{other:?}"),
        };
        assert!(digest_of(&layers[0]).is_some());
        assert_eq!(digest_of(&layers[1]), None);
        assert_eq!(
            layers[1].lines(),
            [(String::new(), "/odyssey::title".into())]
        );
        // the line was taken out of the ended run's record: a second
        // reading tells it anew
        assert!(provenance_layers(&shelf, &rows).1.is_some());
    }
}
