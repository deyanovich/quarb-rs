//! A node made from a value answers that value's provenance (spec:
//! Elevation and aliasing; the user's ruling of 2026-12-23, "Agreed
//! on elevated nodes: resolve to actual sources"): the engine's side
//! of it, held over an adapter that says of some of its nodes that
//! they were made from values ([`ArborAdapter::elevated`]) and from
//! which origins ([`ArborAdapter::elevated_from`]), as a model says it
//! of the nodes it elevates.
//!
//! The answers are held by the parts of each entry, its path, its
//! field and its digest: the provenance string is not held here.

use super::layer::{Layer, provenance_layers};
use super::*;
use crate::thread::prov::Field;

/// Three works under `/books`, each with its `genre`; under
/// `/genres` a node for each of two genres, made from the works'
/// values, and one made from a literal; under `/kinds` a node made
/// from the value of the first of those.
struct Made;

const BOOKS: u64 = 1;
const ILIAD: u64 = 2;
const ODYSSEY: u64 = 3;
const WORKS: u64 = 4;
const GENRES: u64 = 5;
const EPIC: u64 = 6;
const DIDACTIC: u64 = 7;
const LYRIC: u64 = 8;
const KINDS: u64 = 9;
const KIND: u64 = 10;

/// The origins kept by name, written out: an adapter is asked for
/// them in a run that may track none.
fn kept(known: &[(u64, Field)]) -> Origins {
    Origins {
        known: known
            .iter()
            .map(|(node, field)| Origin {
                position: Position(*node),
                command: 0,
                field: *field,
            })
            .collect(),
        ..Origins::default()
    }
}

impl ArborAdapter for Made {
    fn root(&self) -> NodeId {
        NodeId(0)
    }
    fn children(&self, node: NodeId) -> Vec<NodeId> {
        let kids: &[u64] = match node.0 {
            0 => &[BOOKS, GENRES, KINDS],
            BOOKS => &[ILIAD, ODYSSEY, WORKS],
            GENRES => &[EPIC, DIDACTIC, LYRIC],
            KINDS => &[KIND],
            _ => &[],
        };
        kids.iter().copied().map(NodeId).collect()
    }
    fn name(&self, node: NodeId) -> Option<String> {
        let name = match node.0 {
            BOOKS => "books",
            ILIAD => "iliad",
            ODYSSEY => "odyssey",
            WORKS => "works",
            GENRES => "genres",
            EPIC | DIDACTIC | LYRIC => "genre",
            KINDS => "kinds",
            KIND => "kind",
            _ => return None,
        };
        Some(name.to_string())
    }
    fn parent(&self, node: NodeId) -> Option<NodeId> {
        let parent = match node.0 {
            BOOKS | GENRES | KINDS => 0,
            ILIAD | ODYSSEY | WORKS => BOOKS,
            EPIC | DIDACTIC | LYRIC => GENRES,
            KIND => KINDS,
            _ => return None,
        };
        Some(NodeId(parent))
    }
    fn walks_for_references(&self) -> bool {
        true
    }
    fn properties(&self, node: NodeId) -> Vec<(String, Value)> {
        let genre = match node.0 {
            ILIAD | ODYSSEY => "epic",
            WORKS => "didactic",
            _ => return Vec::new(),
        };
        vec![("genre".to_string(), Value::Str(genre.to_string()))]
    }
    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        self.properties(node)
            .into_iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v)
    }
    fn default_value(&self, node: NodeId) -> Option<Value> {
        let value = match node.0 {
            EPIC | KIND => "epic",
            DIDACTIC => "didactic",
            LYRIC => "lyric",
            _ => return None,
        };
        Some(Value::Str(value.to_string()))
    }
    fn elevated(&self, node: NodeId) -> bool {
        matches!(node.0, EPIC | DIDACTIC | LYRIC | KIND)
    }
    fn elevated_from(&self, node: NodeId) -> Origins {
        let genre = Field::of("genre");
        match node.0 {
            EPIC => kept(&[(ILIAD, genre), (ODYSSEY, genre)]),
            DIDACTIC => kept(&[(WORKS, genre)]),
            // made from the value of a node that was itself made
            // from a value
            KIND => kept(&[(EPIC, Field::NONE)]),
            // a literal, and every node that was read
            _ => Origins::default(),
        }
    }
    fn provenance_list(&self, node: NodeId) -> ProvenanceList {
        match self.elevated(node) {
            true => origin_provenance(self, &self.elevated_from(node)),
            false => ProvenanceList::default(),
        }
    }
    fn provenance(&self, node: NodeId) -> Provenance {
        self.provenance_list(node).first()
    }
}

fn values(q: &str) -> Vec<Value> {
    match crate::run(q, &Made).unwrap_or_else(|e| panic!("{q}: {e}")) {
        QueryResult::Values(values) => values,
        QueryResult::Nodes(nodes) => panic!("{q}: {nodes:?}"),
    }
}

fn texts(q: &str) -> Vec<String> {
    values(q).iter().map(|v| v.to_string()).collect()
}

/// The path and the field of an entry record, `-` for a null.
fn parts(entry: &Value) -> String {
    let Value::Record(fields) = entry else {
        panic!("an entry is {entry:?}")
    };
    let part = |key: &str| match fields.get(key) {
        Some(Value::Null) | None => "-".to_string(),
        Some(v) => v.to_string(),
    };
    format!("{}::{}", part("path"), part("field"))
}

/// The entries of each result of `q`, as `:@provenance` answers
/// them: the paths and the fields, the entries of one result joined
/// by a space.
fn entries(q: &str) -> Vec<String> {
    values(&format!("{q} | :@provenance"))
        .iter()
        .map(|row| match row {
            Value::List(entries) => entries.iter().map(parts).collect::<Vec<_>>().join(" "),
            other => panic!("{q}: the entries are {other:?}"),
        })
        .collect()
}

/// A node made from a value answers an entry for each origin of the
/// value, the record of the first, and the first's components under
/// the keys that read one; a node made from a literal answers none
/// and null.
#[test]
fn a_node_made_from_a_value_answers_the_values_entries() {
    assert_eq!(
        entries("/genres/genre"),
        [
            "/books/iliad::genre /books/odyssey::genre",
            "/books/works::genre",
            ""
        ]
    );
    assert_eq!(
        texts("/genres/genre | :%provenance | :path"),
        ["/books/iliad", "/books/works", ""]
    );
    assert_eq!(
        texts("/genres/genre | :%provenance | :field"),
        ["genre", "genre", ""]
    );
    assert_eq!(
        texts("/genres/genre:path"),
        ["/books/iliad", "/books/works", ""]
    );
    assert_eq!(texts("/genres/genre[3]:provenance"), [""]);
    assert_eq!(texts("/genres/genre[3] | :%provenance | :text"), [""]);
    // nothing is filled in for it: no path of its place, no instant
    assert!(resolved_provenance(&Made, NodeId(LYRIC)).entries.is_empty());
    // a node that was read answers its own entry, as ever
    assert_eq!(entries("/books/iliad"), ["/books/iliad::-"]);
    assert_eq!(entries("/genres"), ["/genres::-"]);
}

/// A provenance is led through such a node: a value read from it, and
/// a node made from its value, answer the origins in the data.
#[test]
fn an_origin_at_such_a_node_is_led_through_it() {
    let led = "/books/iliad::genre /books/odyssey::genre";
    assert_eq!(entries("/genres/genre[1]::"), [led]);
    assert_eq!(entries("/kinds/kind"), [led]);
    assert_eq!(entries("/kinds/kind::"), [led]);
    assert_eq!(texts("/kinds/kind:path"), ["/books/iliad"]);
    // the coordinate of a node is the node, as on every node
    assert_eq!(texts("/kinds/kind | :%origin | :id"), [KIND.to_string()]);
}

/// The layer of such a node is the entries of its value, each with
/// the digest of the node it names that the run asks for; and a
/// reference to the node is its own place in the arbor, no path of
/// its data.
#[test]
fn the_layer_bears_the_origins_digests_and_a_reference_the_nodes_place() {
    let digests = texts("/books/* | :ancestry-digest");
    assert_eq!(digests.len(), 3);
    let rows = crate::Query::parse("/genres/genre", &Made)
        .expect("a query")
        .run_traced_prov(
            &Made,
            &crate::Run {
                entry_digests: crate::EntryDigests {
                    ancestry: true,
                    ..Default::default()
                },
                ..crate::Run::ambient()
            },
        )
        .expect("an answer");
    let (layers, told) = provenance_layers(&Made, &rows);
    assert_eq!(told, None);
    let held: Vec<Vec<(Option<String>, Option<String>, Option<String>)>> = layers
        .iter()
        .map(|layer| match layer {
            Layer::Entries(entries) => entries
                .iter()
                .map(|e| (e.path.clone(), e.field.clone(), e.ancestry_digest.clone()))
                .collect(),
            other => panic!("{other:?}"),
        })
        .collect();
    let at = |path: &str, digest: &str| {
        (
            Some(path.to_string()),
            Some("genre".to_string()),
            Some(digest.to_string()),
        )
    };
    assert_eq!(
        held,
        [
            vec![
                at("/books/iliad", &digests[0]),
                at("/books/odyssey", &digests[1])
            ],
            vec![at("/books/works", &digests[2])],
            vec![],
        ]
    );
    // (a thread that stands on a node among values answers a
    // reference to the node)
    let references: Vec<String> = values("/genres/genre || /books/iliad::genre")
        .iter()
        .filter_map(|v| match v {
            Value::Node(reference) => Some(reference.locator.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(
        references,
        ["/genres/genre[1]", "/genres/genre[2]", "/genres/genre[3]"]
    );
}

/// Under one source mounted alone the run has a name for it, which
/// no layer answers (`Run::apex_source`): a node that was read
/// answers it as its source, and a node made from a value answers
/// the sources of its entries, which are that name here. A node
/// made from a literal was read from no source: its source is null,
/// and no name stands in for it. (It answered the lone source's
/// name.)
#[test]
fn a_node_of_no_origin_names_no_source_under_a_source_mounted_alone() {
    let run = crate::Run {
        apex_source: Some("shelf".to_string()),
        ..crate::Run::ambient()
    };
    let sources = |q: &str| -> Vec<String> {
        let out = crate::Query::parse(q, &Made)
            .expect("a query")
            .run(&Made, &run)
            .unwrap_or_else(|e| panic!("{q}: {e}"));
        match out.result {
            QueryResult::Values(values) => values.iter().map(|v| v.to_string()).collect(),
            QueryResult::Nodes(nodes) => panic!("{q}: {nodes:?}"),
        }
    };
    assert_eq!(
        [
            sources("/books/iliad:source"),
            sources("/genres/genre:source"),
            sources("/genres/genre | :%provenance | :source"),
            sources("/genres/genre[3]:provenance"),
        ],
        [
            vec!["shelf"],
            vec!["shelf", "shelf", ""],
            vec!["shelf", "shelf", ""],
            vec![""]
        ]
    );
}

/// Past the bound of its origins a value keeps a count, and the
/// entry that stands for many nodes made from values names the data
/// those were made from: the three nodes of `/genres` under a bound
/// of two are three works, the path they share and no node of
/// `/genres`. Under a bound that holds them all, an entry a datum.
#[test]
fn an_entry_for_many_such_nodes_names_the_data_they_were_made_from() {
    let read = |bound: usize, key: &str| -> Vec<String> {
        let run = crate::Run {
            origins: Some(bound),
            ..crate::Run::ambient()
        };
        let q = format!("/genres/genre:: @| count | :@provenance | :{key}");
        let out = crate::Query::parse(&q, &Made)
            .expect("a query")
            .run(&Made, &run)
            .unwrap_or_else(|e| panic!("{q}: {e}"));
        match out.result {
            QueryResult::Values(values) => values.iter().map(|v| v.to_string()).collect(),
            QueryResult::Nodes(nodes) => panic!("{q}: {nodes:?}"),
        }
    };
    assert_eq!(
        [
            read(2, "path"),
            read(2, "count"),
            read(2, "at-most"),
            read(8, "path"),
            read(8, "count"),
        ],
        [
            vec!["/books"],
            vec!["3"],
            vec!["false"],
            vec!["/books/iliad, /books/odyssey, /books/works"],
            vec![", , "],
        ]
    );
}

/// A set that passes its bound in a run holds no node its adapter
/// made: their data points are counted as they come in. One made
/// where no run answers for its nodes, by hand here, holds them, and
/// the reader of its entries leads them through while its span tells
/// its points apart: the ten nodes of this arbor, four of them made
/// from values, answer the data and no node of `/genres/genre` or
/// `/kinds/kind`.
#[test]
fn a_span_that_holds_such_nodes_is_led_through_where_it_is_read() {
    let mut set = Origins::default();
    for node in 1..=KIND {
        set.insert(Origin::at(Position(node), 0));
    }
    assert!(set.many.is_some(), "{set:?}");
    let entries: Vec<String> = origin_provenance(&Made, &set)
        .entries
        .iter()
        .map(|e| {
            format!(
                "{}::{}",
                e.path.as_deref().unwrap_or("-"),
                e.field.as_deref().unwrap_or("-")
            )
        })
        .collect();
    assert_eq!(
        entries,
        [
            "/books::-",
            "/books/iliad::-",
            "/books/odyssey::-",
            "/books/works::-",
            "/genres::-",
            "/books/iliad::genre",
            "/books/odyssey::genre",
            "/books/works::genre",
            "/kinds::-",
        ]
    );
}

/// Origins are combined as a run combines them, each datum once,
/// whether a run is in progress or not.
#[test]
fn origins_are_combined_each_datum_once() {
    let genre = Field::of("genre");
    let combined = origins_combined(
        &Made,
        &[
            kept(&[(ILIAD, genre)]),
            kept(&[(ODYSSEY, genre), (ILIAD, genre)]),
            Origins::default(),
        ],
    );
    assert_eq!(combined, kept(&[(ILIAD, genre), (ODYSSEY, genre)]));
    assert_eq!(
        origin_provenance(&Made, &combined)
            .entries
            .iter()
            .map(|e| (e.path.as_deref(), e.field.as_deref()))
            .collect::<Vec<_>>(),
        [
            (Some("/books/iliad"), Some("genre")),
            (Some("/books/odyssey"), Some("genre"))
        ]
    );
}
