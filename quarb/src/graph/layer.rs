//! The provenance layer of a run (spec: The Provenance Layer; the
//! user's rulings of 2026-12-05, D26 to D29, AS109, AS111).
//!
//! Where a host asks for it, evaluating a query yields a third thing
//! beside its answer and its diagnostics: for each scalar of each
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

/// The layer of one traced result: of a node result its own entry,
/// of a value the lists of its provenance in the value's shape.
pub fn provenance_layer(adapter: &impl AstAdapter, row: &Traced) -> Layer {
    match &row.topic {
        None => Layer::Entries(vec![resolved_provenance(adapter, row.node).own()]),
        Some(value) => layer_of(adapter, value, &row.prov),
    }
}

/// The row read whole behind a value's provenance, where it is one:
/// one origin and no part, every property of its node.
fn whole_row(prov: &Prov) -> Option<crate::Origin> {
    match (prov.origins.known.as_slice(), prov.origins.more) {
        ([row], 0) if prov.parts.is_empty() && row.field.is_all() => Some(*row),
        _ => None,
    }
}

fn layer_of(adapter: &impl AstAdapter, value: &Value, prov: &Prov) -> Layer {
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
                _ => Layer::Entries(origin_entries(adapter, &prov.origins).0),
            }
        }
        // A scalar, and a value that a command computed as a whole:
        // one list, the value's.
        _ => Layer::Entries(origin_entries(adapter, &prov.origins).0),
    }
}

impl Layer {
    /// The layer as a value, for a host that hands it as data or
    /// writes it as a document: a list of entry records where the
    /// answer has a scalar, a record where it has a record, a list
    /// where it has a list. An entry is the record of the
    /// specification, `%(source; path; field; instant; instant-from;
    /// dpid; claim; count; at-most; query)`.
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
    /// of it answers, `?/lib/books/2::title#books/2`, and null where
    /// the value has no origin. The answer's file and this one then
    /// have one header and one row for one row.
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
