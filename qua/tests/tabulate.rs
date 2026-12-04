//! `@| csv` and `@| pretty` (lang/TODO.md): the whole stream as one
//! CSV document or one aligned table, with an optional column list.

use quarb::QueryResult;

fn doc() -> quarb_json::JsonAdapter {
    quarb_json::JsonAdapter::parse(
        r#"{"books":[{"title":"Anna Karenina","year":1877,"pages":474},
                     {"title":"Resurrection","year":1899},
                     {"title":"Hadji Murat, a novel","year":1912,"pages":80}]}"#,
    )
    .unwrap()
}

fn one(q: &str) -> String {
    match quarb::run(q, &doc()).unwrap() {
        QueryResult::Values(vs) => {
            assert_eq!(vs.len(), 1, "one document");
            vs[0].to_string()
        }
        _ => panic!("expected values"),
    }
}

#[test]
fn csv_is_one_document_with_its_header() {
    assert_eq!(
        one("/books/* | %(::title; ::year; ::pages) @| csv"),
        "title,year,pages\nAnna Karenina,1877,474\nResurrection,1899,\n\"Hadji Murat, a novel\",1912,80"
    );
}

#[test]
fn named_columns_select_and_order() {
    assert_eq!(
        one("/books/* | %(::title; ::year; ::pages) @| csv(year; title)"),
        "year,title\n1877,Anna Karenina\n1899,Resurrection\n1912,\"Hadji Murat, a novel\""
    );
    // a column no record has is a column of empty cells
    assert_eq!(
        one("/books/* | %(::title) @| [..2] @| csv(title; isbn)"),
        "title,isbn\nAnna Karenina,\nResurrection,"
    );
}

#[test]
fn table_aligns_under_a_rule() {
    assert_eq!(
        one("/books/* | %(::title; ::year) @| [..2] @| pretty"),
        "title          year\n-------------  ----\nAnna Karenina  1877\nResurrection   1899"
    );
    assert_eq!(
        one("/books/* | %(::title; ::year) @| [..2] @| pretty(year)"),
        "year\n----\n1877\n1899"
    );
}

#[test]
fn scalars_ride_a_value_column() {
    assert_eq!(one("/books/* | ::year @| csv"), "value\n1877\n1899\n1912");
}

#[test]
fn the_commands_ride_the_context_pipe_only() {
    assert!(quarb::run("/books/* | %(::title) | csv", &doc()).is_err());
    assert!(quarb::run("/books/* | %(::title) @| csv(::title)", &doc()).is_err());
}
