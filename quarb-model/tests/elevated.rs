//! A node that a model elevates answers the provenance of the value
//! it was made from (spec: Elevation and aliasing; the user's ruling
//! of 2026-12-23, "Agreed on elevated nodes: resolve to actual
//! sources"): an entry for each origin of that value in the sources
//! the model mounts, as a value of several origins answers. Until
//! 0.80 such a node answered a derivation, the word `model` and its
//! container's name as its source.
//!
//! The answers are held by the parts of each entry, its path and its
//! field: the provenance STRING is another matter and is not held
//! here. The one source is mounted alone, so no entry names a source
//! (the tool's test `elevated_provenance` holds the sources of two
//! named mounts).

use quarb::{ArborAdapter, NodeId, Value};
use quarb_json::JsonAdapter;
use quarb_model::{ModelAdapter, parse_model};
use std::cell::Cell;

/// Three books, two of one genre.
const SHELF: &str = r#"{"books": [
    {"title": "The Iliad",      "genre": "epic"},
    {"title": "The Odyssey",    "genre": "epic"},
    {"title": "Works and Days", "genre": "didactic"}]}"#;

fn shelf(statements: &str) -> ModelAdapter<JsonAdapter> {
    ModelAdapter::new(
        JsonAdapter::parse(SHELF).unwrap(),
        parse_model(statements).unwrap(),
    )
}

fn values(a: &impl ArborAdapter, q: &str) -> Vec<String> {
    match quarb::run(q, a).unwrap_or_else(|e| panic!("{q}: {e}")) {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(ns) => ns
            .into_iter()
            .map(|n| a.name(n).unwrap_or_default())
            .collect(),
    }
}

fn nodes(a: &impl ArborAdapter, q: &str) -> Vec<NodeId> {
    match quarb::run(q, a).unwrap_or_else(|e| panic!("{q}: {e}")) {
        quarb::QueryResult::Nodes(ns) => ns,
        quarb::QueryResult::Values(vs) => panic!("{q}: {vs:?}"),
    }
}

/// The paths and the fields of the entries of each result's
/// provenance, read as a query reads them: `path::field` for each
/// entry, the entries of one result joined by a space.
fn origins(a: &impl ArborAdapter, q: &str) -> Vec<String> {
    let rows = match quarb::run(&format!("{q} | :@provenance"), a)
        .unwrap_or_else(|e| panic!("{q}: {e}"))
    {
        quarb::QueryResult::Values(vs) => vs,
        quarb::QueryResult::Nodes(ns) => panic!("{q}: {ns:?}"),
    };
    let text = |entry: &Value, key: &str| match entry {
        Value::Record(fields) => fields
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| match v {
                Value::Null => "-".to_string(),
                other => other.to_string(),
            })
            .unwrap_or_else(|| panic!("{q}: no {key} in {entry:?}")),
        other => panic!("{q}: an entry is {other:?}"),
    };
    rows.iter()
        .map(|row| match row {
            Value::List(entries) => entries
                .iter()
                .map(|e| format!("{}::{}", text(e, "path"), text(e, "field")))
                .collect::<Vec<_>>()
                .join(" "),
            other => panic!("{q}: the entries are {other:?}"),
        })
        .collect()
}

const UNIQUE: &str = "node /genres/genre: /books/*::genre @| unique;";
const PLAIN: &str = "node /genres/genre: /books/*::genre;";

/// The three books: `epic` stands in two of them and `didactic` in
/// one. The node of each answers an entry for each book its value was
/// read from, the property with it, as the value itself answers
/// where the same query is run over the source; the record holds the
/// first entry's parts, and the keys that read one component read the
/// first entry's.
#[test]
fn an_elevated_node_answers_the_origins_of_its_value() {
    let a = shelf(UNIQUE);
    assert_eq!(
        origins(&a, "/genres/*"),
        ["/books/1::genre /books/2::genre", "/books/3::genre"]
    );
    // as the constructor's own values answer
    assert_eq!(
        origins(&a, "/genres/*"),
        origins(&a, "/books/*::genre @| unique")
    );
    assert_eq!(
        values(&a, "/genres/* | :%provenance | :path"),
        ["/books/1", "/books/3"]
    );
    assert_eq!(
        values(&a, "/genres/* | :%provenance | :field"),
        ["genre", "genre"]
    );
    assert_eq!(values(&a, "/genres/*:path"), ["/books/1", "/books/3"]);
    // the nodes are what they were: their values, their names and
    // their places in the model's arbor
    assert_eq!(values(&a, "/genres/*::"), ["epic", "didactic"]);
    assert_eq!(
        values(&a, "/genres/* | :name-path"),
        ["/genres/genre", "/genres/genre"]
    );
}

/// A constructor with no `unique`: the model makes one node of the
/// rows that hold one value, and the node is made from them all.
#[test]
fn a_value_of_several_rows_is_one_node_with_their_origins() {
    let a = shelf(PLAIN);
    assert_eq!(values(&a, "/genres/*::"), ["epic", "didactic"]);
    assert_eq!(
        origins(&a, "/genres/*"),
        ["/books/1::genre /books/2::genre", "/books/3::genre"]
    );
    assert_eq!(
        values(&a, "/genres/* | :%provenance | :path"),
        ["/books/1", "/books/3"]
    );
    assert_eq!(values(&a, "/genres/*:path"), ["/books/1", "/books/3"]);
}

/// A value read from an elevated node is led through the node to the
/// data: its entries are the node's.
#[test]
fn a_value_read_from_an_elevated_node_answers_the_nodes_origins() {
    let a = shelf(PLAIN);
    assert_eq!(
        origins(&a, "/genres/*::"),
        ["/books/1::genre /books/2::genre", "/books/3::genre"]
    );
}

/// What the adapter answers of such a node, asked without a query:
/// that it was made from a value, the entries of that value's
/// origins, and as its one entry the first of them. The model's
/// adapter keeps the contract that every adapter is held to.
#[test]
fn the_adapter_answers_the_entries_and_the_first_of_them() {
    let a = shelf(UNIQUE);
    let genres = nodes(&a, "/genres/*");
    let parts = |n: NodeId| -> Vec<(Option<String>, Option<String>)> {
        a.provenance_list(n)
            .entries
            .into_iter()
            .map(|e| (e.path, e.field))
            .collect()
    };
    let at = |path: &str| (Some(path.to_string()), Some("genre".to_string()));
    assert!(a.elevated(genres[0]) && a.elevated(genres[1]));
    assert_eq!(parts(genres[0]), [at("/books/1"), at("/books/2")]);
    assert_eq!(parts(genres[1]), [at("/books/3")]);
    for n in &genres {
        assert_eq!(
            Some(a.provenance(*n)),
            a.provenance_list(*n).entries.into_iter().next()
        );
    }
    assert_eq!(a.elevated_from(genres[0]).known.len(), 2);
    assert_eq!(a.elevated_from(genres[1]).known.len(), 1);
    assert_eq!(quarb::conformance::check(&a, 10_000), Vec::<String>::new());
}

/// A node made from a literal has no origin and answers an empty
/// provenance: no entry, and null for every component.
#[test]
fn a_node_made_from_a_literal_answers_an_empty_provenance() {
    let a = shelf("node /marks/mark: ^ | \"read\";");
    assert_eq!(values(&a, "/marks/*::"), ["read"]);
    assert_eq!(origins(&a, "/marks/*"), [""]);
    for key in [":path", ":source", ":instant", ":dpid", ":provenance"] {
        assert_eq!(values(&a, &format!("/marks/*{key}")), [""], "{key}");
    }
    for part in ["path", "field", "source", "text"] {
        assert_eq!(
            values(&a, &format!("/marks/* | :%provenance | :{part}")),
            [""],
            "{part}"
        );
    }
    let mark = nodes(&a, "/marks/*")[0];
    assert!(a.elevated(mark));
    assert!(a.provenance_list(mark).entries.is_empty());
    assert!(a.elevated_from(mark).is_empty());
}

/// A model over a model: a constructor that reads an earlier derived
/// container leads through it to the base's origins, and a third
/// through the two.
#[test]
fn a_constructor_over_an_earlier_container_leads_to_the_base() {
    let a = shelf(
        "node /genres/genre: /books/*::genre;\n\
         node /kinds/kind: /genres/*::;\n\
         node /sorts/sort: /kinds/*::;",
    );
    let led = ["/books/1::genre /books/2::genre", "/books/3::genre"];
    assert_eq!(values(&a, "/sorts/*::"), ["epic", "didactic"]);
    assert_eq!(origins(&a, "/kinds/*"), led);
    assert_eq!(origins(&a, "/sorts/*"), led);
    assert_eq!(origins(&a, "/sorts/*::"), led);
    assert_eq!(values(&a, "/sorts/*:path"), ["/books/1", "/books/3"]);
}

/// An aliased node is its base node under a role and answers that
/// node's provenance, as before: it was made from no value.
#[test]
fn an_aliased_node_answers_as_its_base_node() {
    let a = shelf("node /epics/book: /books/*[::genre = \"epic\"];");
    assert_eq!(values(&a, "/epics/*:path"), ["/books/1", "/books/2"]);
    assert_eq!(
        values(&a, "/epics/*:path"),
        values(&a, "/books/*[..2]:path")
    );
    for role in nodes(&a, "/epics/*") {
        let base = a.intrinsic(role);
        assert_ne!(role, base);
        assert!(!a.elevated(role));
        assert!(a.elevated_from(role).is_empty());
        assert_eq!(a.provenance_list(role), a.base().provenance_list(base));
        assert_eq!(a.provenance(role), a.base().provenance(base));
    }
}

/// A container is the model's own node: the model made it, and it
/// was read from no source, as a node made from a literal. It has no
/// origin and answers an empty provenance (spec: Elevation and
/// aliasing, "So does the container: the model made it, and it was
/// read from no source"): no entry, null under every key. What it is
/// beside that stands: its place in the model's arbor, by which it
/// prints and a reference to it is written.
///
/// Until this was ruled it answered its own place as its `:path`,
/// `/genres`, and one entry of that path (and under the tool the
/// time of the source's file as its instant); until 0.80 a
/// derivation as its source.
#[test]
fn a_container_answers_an_empty_provenance() {
    let a = shelf(UNIQUE);
    let genres = nodes(&a, "/genres")[0];
    assert!(a.elevated(genres));
    assert!(a.elevated_from(genres).is_empty());
    assert!(a.provenance(genres).is_empty());
    assert!(a.provenance_list(genres).entries.is_empty());
    assert_eq!(origins(&a, "/genres"), [""]);
    for key in [":path", ":source", ":instant", ":dpid", ":provenance"] {
        assert_eq!(values(&a, &format!("/genres{key}")), [""], "{key}");
    }
    for part in ["path", "source", "instant", "text"] {
        assert_eq!(
            values(&a, &format!("/genres | :%provenance | :{part}")),
            [""],
            "{part}"
        );
    }
    // its place, and a reference to it (a thread that stands on it
    // among values)
    assert_eq!(values(&a, "/genres | :name-path"), ["/genres"]);
    assert_eq!(
        values(&a, "/genres || /books/1::title"),
        ["/genres", "The Iliad"]
    );
    // a value read at the container, the number of its members, was
    // read from no source either
    assert_eq!(values(&a, "/genres:::n-rows"), ["2"]);
    assert_eq!(origins(&a, "/genres:::n-rows"), [""]);
    assert_eq!(quarb::conformance::check(&a, 10_000), Vec::<String>::new());
}

/// A model over `books`, each a title and a genre, as JSON.
fn shelf_of(
    books: impl IntoIterator<Item = (String, String)>,
    statements: &str,
) -> ModelAdapter<JsonAdapter> {
    let books: Vec<String> = books
        .into_iter()
        .map(|(title, genre)| format!(r#"{{"title": "{title}", "genre": "{genre}"}}"#))
        .collect();
    ModelAdapter::new(
        JsonAdapter::parse(&format!(r#"{{"books": [{}]}}"#, books.join(", "))).unwrap(),
        parse_model(statements).unwrap(),
    )
}

/// The entries of the one answer of `q`, by the keys read: each as
/// a list in its text.
fn many(a: &impl ArborAdapter, q: &str) -> [Vec<String>; 4] {
    ["path", "count", "at-most", "source"]
        .map(|key| values(a, &format!("{q} | :@provenance | :{key}")))
}

/// Past the bound of its origins a value keeps the count of its data
/// points and not their names. Where the data points are nodes that
/// the model elevated, the entry that stands for them names the
/// actual sources, as the entries of one such node do (the user's
/// words of 2026-12-23, "Agreed on elevated nodes: resolve to actual
/// sources"): the count of the data points that the nodes were made
/// from, each once, and the path those share. Twelve nodes of a book
/// each are twelve books; twelve nodes of two books each are
/// twenty-four; the nodes of two containers made from the same
/// twelve books, their genres and their titles, are twelve.
///
/// Until this was ruled the entry named the model's layer, the
/// container by its place and the number of the nodes: `/genres`,
/// 12.
#[test]
fn an_entry_for_many_elevated_nodes_names_the_data_they_were_made_from() {
    let counted = "/genres/*:: @| count";
    let twelve = || (1..=12).map(|i| (format!("Book {i}"), format!("genre {i}")));
    let a = shelf_of(twelve(), PLAIN);
    assert_eq!(values(&a, counted), ["12"]);
    let pairs = shelf_of(
        (1..=24).map(|i| (format!("Book {i}"), format!("genre {}", (i + 1) / 2))),
        PLAIN,
    );
    assert_eq!(values(&pairs, counted), ["12"]);
    let both = shelf_of(
        twelve(),
        "node /genres/genre: /books/*::genre;\nnode /titles/title: /books/*::title;",
    );
    let joined = "/genres/*:: || /titles/*:: @| count";
    assert_eq!(values(&both, joined), ["24"]);
    assert_eq!(
        [
            many(&a, counted),
            many(&pairs, counted),
            many(&both, joined)
        ],
        [
            [vec!["/books"], vec!["12"], vec!["false"], vec![""]],
            [vec!["/books"], vec!["24"], vec!["false"], vec![""]],
            [vec!["/books"], vec!["12"], vec!["false"], vec![""]],
        ]
    );
}

/// The data points are counted as the nodes come in, so the count
/// needs no list of the nodes: eighteen nodes picked unevenly out of
/// twenty-seven, which a set of origins knows by their range alone,
/// are the eighteen books they were made from, as the twenty-seven
/// in their order are their twenty-seven. (While the nodes
/// themselves were counted, and led through where the entry was
/// read, the eighteen could not be listed and answered their
/// container, `/genres`, 18.)
#[test]
fn nodes_a_set_knows_by_their_range_alone_are_their_data_points_too() {
    // two genres kept then one left, nine times over
    let a = shelf_of(
        (1..=27).map(|i| {
            let kept = if i % 3 == 0 { "z" } else { "a" };
            (format!("Book {i}"), format!("{kept} {i:02}"))
        }),
        PLAIN,
    );
    let picked = "/genres/*[:: < 'm']:: @| count";
    assert_eq!(values(&a, picked), ["18"]);
    assert_eq!(
        [many(&a, picked), many(&a, "/genres/*:: @| count")],
        [
            [vec!["/books"], vec!["18"], vec!["false"], vec![""]],
            [vec!["/books"], vec!["27"], vec!["false"], vec![""]],
        ]
    );
}

/// A source that counts the reads of one property.
struct Counted {
    inner: JsonAdapter,
    read: Cell<usize>,
}

impl ArborAdapter for Counted {
    quarb::forward_arbor_adapter!(inner; except property);
    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        if name == "genre" {
            self.read.set(self.read.get() + 1);
        }
        self.inner.property(node, name)
    }
}

/// Provenance is on demand (the owner's rule: a run that asks for
/// none pays nothing). The constructor reads `genre` of the three
/// books, once each: a run that reads the nodes, their values or
/// references to them, and no provenance, has run the container's
/// query once. The first read of a provenance of one of its nodes
/// runs it once more, for the origins of them all, and the next
/// reads run nothing.
///
/// (The components read here take no digest: a digest reads the
/// properties of the node it is taken of, which this source would
/// count.)
#[test]
fn the_constructor_runs_again_only_where_a_provenance_is_read() {
    let a = ModelAdapter::new(
        Counted {
            inner: JsonAdapter::parse(SHELF).unwrap(),
            read: Cell::new(0),
        },
        parse_model(PLAIN).unwrap(),
    );
    let read = || a.base().read.get();
    assert_eq!(read(), 0);
    assert_eq!(values(&a, "/genres/*::"), ["epic", "didactic"]);
    assert_eq!(read(), 3);
    assert_eq!(values(&a, "/genres/* @| count"), ["2"]);
    // (references to the nodes: threads that stand on them among
    // values)
    assert_eq!(
        values(&a, "/genres/* || /books/1::title"),
        ["/genres/genre[1]", "/genres/genre[2]", "The Iliad"]
    );
    assert_eq!(values(&a, "/genres/* | :name-path").len(), 2);
    assert_eq!(read(), 3);
    assert_eq!(values(&a, "/genres/*[1]:path"), ["/books/1"]);
    assert_eq!(read(), 6);
    assert_eq!(values(&a, "/genres/*:path"), ["/books/1", "/books/3"]);
    assert_eq!(
        values(&a, "/genres/*:source"),
        values(&a, "/books/*[..2]:source")
    );
    assert_eq!(values(&a, "/genres/*::"), ["epic", "didactic"]);
    assert_eq!(read(), 6);
}

/// The cost of a count over elevated nodes, by the source's reads
/// of `genre`: the constructor reads the twelve books once when the
/// container is built. A run that tracks nothing reads them no more.
/// A run that tracks its values' origins counts the data points of
/// the nodes as they come in past the bound, so it runs the
/// constructor once more, for the origins of the nodes, where the
/// count passes the bound, and reading the provenance afterwards
/// runs nothing. Within the bound the origins are found at the
/// reading, as before (`the_constructor_runs_again_only_where_a_
/// provenance_is_read`).
///
/// (While the nodes themselves were counted, the second run was at
/// the first reading of the count's provenance: 12 after the tracked
/// run, 24 after the reading.)
#[test]
fn a_tracked_run_past_the_bound_pays_for_the_nodes_origins_in_the_run() {
    let books: Vec<String> = (1..=12)
        .map(|i| format!(r#"{{"title": "Book {i}", "genre": "genre {i}"}}"#))
        .collect();
    let shelf = || {
        ModelAdapter::new(
            Counted {
                inner: JsonAdapter::parse(&format!(r#"{{"books": [{}]}}"#, books.join(", ")))
                    .unwrap(),
                read: Cell::new(0),
            },
            parse_model(PLAIN).unwrap(),
        )
    };
    let counted = "/genres/*:: @| count";
    // a run that tracks nothing
    let a = shelf();
    assert_eq!(values(&a, counted), ["12"]);
    let untracked = a.base().read.get();
    // a run that tracks, past the bound
    let a = shelf();
    let read = || a.base().read.get();
    let rows = quarb::Query::parse(counted, &a)
        .unwrap()
        .run_traced_prov(&a, &quarb::Run::ambient())
        .unwrap();
    let after_the_run = read();
    let entries = |layers: Vec<quarb::Layer>| -> Vec<(Option<String>, Option<u64>)> {
        match &layers[0] {
            quarb::Layer::Entries(entries) => {
                entries.iter().map(|e| (e.path.clone(), e.count)).collect()
            }
            other => panic!("{other:?}"),
        }
    };
    let first = entries(quarb::provenance_layers(&a, &rows).0);
    let after_the_reading = read();
    assert_eq!(first, [(Some("/books".to_string()), Some(12))]);
    // a run that tracks, within the bound: eight of the twelve
    let b = shelf();
    let within = quarb::Query::parse("/genres/*[..8]:: @| count", &b)
        .unwrap()
        .run_traced_prov(&b, &quarb::Run::ambient())
        .unwrap();
    let within_after_the_run = b.base().read.get();
    quarb::provenance_layers(&b, &within);
    assert_eq!(
        [
            untracked,
            after_the_run,
            after_the_reading,
            within_after_the_run,
            b.base().read.get()
        ],
        [12, 24, 24, 12, 24]
    );
}
