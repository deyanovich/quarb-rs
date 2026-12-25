//! A database declares its tables (the user's ruling of 2026-12-22,
//! "L105: agreed, (a) - warning"): a child step from the root under a
//! name that is none of them names no table, and the run says so
//! with the tables that are there (UNKNOWN_TABLE). It answered
//! nothing in silence, `/books/* @| count` being 0 over a database
//! whose table is `book`. Every line here is the engine's.

use quarb::{ArborAdapter, Value};
use quarb_relational::{RelationalModel, RowSpec, TableSpec};

fn spec(name: &str, columns: &[&str]) -> TableSpec {
    TableSpec {
        name: name.to_string(),
        columns: columns.iter().map(|c| c.to_string()).collect(),
        pk: Some(0),
        key: vec![0],
        fks: Vec::new(),
        json_columns: Vec::new(),
        column_types: Vec::new(),
        stored: None,
    }
}

/// Two tables of books and their authors, and a table of loans that
/// holds no row.
fn library() -> RelationalModel {
    let row = |id: i64, text: &str| RowSpec {
        rowid: Some(id),
        values: vec![Value::Int(id), Value::Str(text.into())],
    };
    RelationalModel::build(vec![
        (
            spec("author", &["id", "name"]),
            vec![row(1, "Homer"), row(2, "Hesiod")],
        ),
        (
            spec("book", &["id", "title"]),
            vec![row(1, "Iliad"), row(2, "Odyssey"), row(3, "Theogony")],
        ),
        (spec("loan", &["id", "reader"]), Vec::new()),
    ])
}

/// The answer, a node by its locator, and the lines the run was told.
fn told(model: &RelationalModel, q: &str) -> (Vec<String>, Vec<String>) {
    let out = quarb::Query::parse(q, model)
        .unwrap_or_else(|e| panic!("{q}: {e}"))
        .run(model, &quarb::Run::default())
        .unwrap_or_else(|e| panic!("{q}: {e}"));
    let answer = match out.result {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| model.locator(n)).collect(),
    };
    (answer, out.diagnostics.iter().map(|d| d.line()).collect())
}

#[test]
fn the_root_declares_the_tables_and_a_table_nothing() {
    let model = library();
    let declared = model
        .declared_children(model.root())
        .expect("a database says");
    assert_eq!((declared.one, declared.many), ("table", "tables"));
    assert_eq!(declared.names, ["author", "book", "loan"]);
    for table in model.children(model.root()) {
        assert_eq!(model.declared_children(table), None);
        for row in model.children(table) {
            assert_eq!(model.declared_children(row), None);
        }
    }
}

/// The line of a step that names `books`, which is no table.
const NO_BOOKS: &str = "warning UNKNOWN_TABLE (/books): '/books' names no table; the tables \
                        there: author, book, loan. Name what is there: qua man UNKNOWN_TABLE";

#[test]
fn a_step_that_names_no_table_is_told() {
    let model = library();
    let run = |q: &str| {
        let (answer, lines) = told(&model, q);
        assert_eq!(lines, [NO_BOOKS], "{q}");
        answer
    };
    // the answer is the one it was, and the run says why
    assert_eq!(run("/books/* @| count"), ["0"]);
    assert_eq!(run("/books/*::title"), Vec::<String>::new());
    assert_eq!(run("/books"), Vec::<String>::new());
    assert_eq!(run("/books/1::title"), Vec::<String>::new());
    // one line a name, however many steps name it and however many
    // rows ask: a path at the root inside a predicate
    assert_eq!(run("/book/*[::title = ^/books/*::title] @| count"), ["0"]);
    // a name under a predicate that would keep nothing is a name
    // that is not there all the same
    assert_eq!(run(r#"/books[::title = "Iliad"] @| count"#), ["0"]);
    // a name that needs quotes is written in them
    assert_eq!(
        told(&model, r#"/"the books"/*"#),
        (
            Vec::new(),
            vec![
                "warning UNKNOWN_TABLE (/\"the books\"): '/\"the books\"' names no table; the \
                 tables there: author, book, loan. Name what is there: qua man UNKNOWN_TABLE"
                    .to_string()
            ]
        )
    );
}

#[test]
fn what_names_nothing_and_what_is_there_is_quiet() {
    let model = library();
    let quiet = |q: &str| {
        let (answer, lines) = told(&model, q);
        assert!(lines.is_empty(), "{q}: {lines:?}");
        answer
    };
    // the tables that are there, the one with no row among them
    assert_eq!(quiet("/book/* @| count"), ["3"]);
    assert_eq!(quiet("/loan/* @| count"), ["0"]);
    assert_eq!(quiet("/loan/*::reader"), Vec::<String>::new());
    // a row that is not there is an ordinary answer
    assert_eq!(quiet("/book/9"), Vec::<String>::new());
    assert_eq!(quiet("/loan/1"), Vec::<String>::new());
    // a wildcard, a pattern, a test of the name and a descendant
    // step name no table
    assert_eq!(quiet("/* @| count"), ["3"]);
    assert_eq!(quiet("/books*/* @| count"), ["0"]);
    assert_eq!(quiet(r#"/*[:name = "books"] @| count"#), ["0"]);
    assert_eq!(quiet("//books @| count"), ["0"]);
    // a table that is there under a predicate that keeps nothing
    assert_eq!(quiet(r#"/book[:name = "x"]/* @| count"#), ["0"]);
    // a path inside a predicate starts at the row: a child a row
    // lacks is a cell it lacks, and no table is named
    assert_eq!(quiet("/book/*[::title = /books/*::title] @| count"), ["0"]);
}
