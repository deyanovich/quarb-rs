//! What a statement's query would be told as a query, the model is
//! told as well (spec: Node Constructors; the user's ruling of
//! 2026-11-29, relayed by lang: "Using /*::genre | unique on a
//! non-list value is not an example to be taught - it's a semantic
//! mistake", and of the model, "yes, the model should warn too").
//!
//! `node /genres/genre: /books/*::genre | unique;` keeps distinct
//! values by the model's own rule, so `| unique`, a list command
//! over lone values, changed nothing there; as a query it raises
//! NOT_A_LIST. The model ran the statement's query and dropped what
//! the run was told, so it loaded in silence.

use quarb::QueryResult;
use quarb_json::JsonAdapter;
use quarb_model::{ModelAdapter, parse_model};

fn library(statement: &str) -> ModelAdapter<JsonAdapter> {
    let base = JsonAdapter::parse(
        r#"{"books": [
            {"title": "Iliad", "genre": "epic"},
            {"title": "Odyssey", "genre": "epic"},
            {"title": "Antigone", "genre": "tragedy"},
            {"title": "Oedipus Rex", "genre": "tragedy"},
            {"title": "The Clouds", "genre": "comedy"}
        ]}"#,
    )
    .unwrap();
    ModelAdapter::new(base, parse_model(statement).unwrap())
}

fn genres(a: &ModelAdapter<JsonAdapter>) -> usize {
    match quarb::run("/genres/*", a).unwrap() {
        QueryResult::Nodes(ns) => ns.len(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_node_statement_is_told_what_its_query_is_told() {
    let _ = quarb::take_at_mount();
    // the list command over lone values: the same three nodes, and
    // the telling a query gets, under the statement's head
    let a = library("node /genres/genre: /books/*::genre | unique;");
    assert_eq!(genres(&a), 3);
    let told: Vec<String> = quarb::take_at_mount().iter().map(|d| d.line()).collect();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].starts_with(
            "warning NOT_A_LIST (node /genres/genre): 'unique' takes a list: after the plain \
             pipe it was handed a lone value 5 times (the first: \"epic\") and read each as a list of one"
        ),
        "{told:?}"
    );
    // a container is built once: a second use tells nothing more
    assert_eq!(genres(&a), 3);
    assert!(quarb::take_at_mount().is_empty());
    // the aggregate form is the one that keeps distinct values, and
    // is told nothing; so is the statement with no command at all
    for statement in [
        "node /genres/genre: /books/*::genre @| unique;",
        "node /genres/genre: /books/*::genre;",
    ] {
        let a = library(statement);
        assert_eq!(genres(&a), 3, "{statement}");
        let told: Vec<String> = quarb::take_at_mount().iter().map(|d| d.line()).collect();
        assert!(told.is_empty(), "{statement}: {told:?}");
    }
}
