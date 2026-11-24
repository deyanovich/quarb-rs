//! A body fed its context as a whole reads every member (ruling
//! 2026-11-20): after `@|`, in a record's field after it, in an
//! aggregate push's body, with or without a selector, there is no
//! current row, so a bare projection is the list of the members'
//! properties (as `@@_::prop` answers it, and as `:field` reads the
//! members' records), a path with steps starts from every member's
//! node, and a reducer's `--of=` or a key is read on each member.
//! Until 0.73 each of these read the first member alone, without a
//! word: `/row | .c(::Pclass) | .t@{.c}(sum(::Fare))` pushed the
//! partition's first fare, and `@| %(s = sum(--of=::Fare))` the first
//! fare times the count.

use quarb::{QueryResult, Value};

fn books() -> quarb_json::JsonAdapter {
    quarb_json::JsonAdapter::parse(
        r#"{"books":[
            {"title":"Iliad","genre":"epic","year":-750},
            {"title":"Odyssey","genre":"epic","year":-725},
            {"title":"Emma","genre":"novel","year":1815},
            {"title":"Hamlet","genre":"tragedy","year":1603}]}"#,
    )
    .unwrap()
}

fn shelves() -> quarb_json::JsonAdapter {
    quarb_json::JsonAdapter::parse(
        r#"{"shelves":[
            {"name":"a","books":[{"y":1},{"y":2}]},
            {"name":"b","books":[{"y":3}]}]}"#,
    )
    .unwrap()
}

fn rows_in(doc: &quarb_json::JsonAdapter, q: &str) -> Vec<String> {
    let run = quarb::Run::ambient();
    let out = quarb::Query::parse(q, doc)
        .unwrap_or_else(|e| panic!("{q}: {e}"))
        .run(doc, &run)
        .unwrap_or_else(|e| panic!("{q}: {e}"));
    match out.result {
        QueryResult::Values(vs) => vs.iter().map(Value::display_form).collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| format!("{n:?}")).collect(),
    }
}

fn rows(q: &str) -> Vec<String> {
    rows_in(&books(), q)
}

#[test]
fn a_projection_is_the_list_of_the_members_properties() {
    // one value, the list, in the context's order
    assert_eq!(rows("/books/* @| (::year)"), ["@(-750; -725; 1815; 1603)"]);
    // what the context operand answers
    assert_eq!(
        rows("/books/* @| (@@_::year)"),
        ["@(-750; -725; 1815; 1603)"]
    );
    // so a command on it reduces the members through the plain pipe;
    // the aggregation pipe meets one thread, which holds the list
    // (ruling 2026-11-22), and the spread hands it the members
    assert_eq!(rows("/books/* @| (::year | sum)"), ["1943"]);
    assert_eq!(rows("/books/* @| (::year | count)"), ["4"]);
    assert_eq!(rows("/books/* @| (::year | ... @| sum)"), ["1943"]);
    assert_eq!(rows("/books/* @| (::year @| count)"), ["1"]);
    // a record's fields after the aggregation pipe
    assert_eq!(
        rows("/books/* @| %(s = (::year | sum); n = count; all = ::title)"),
        ["%(s = 1943; n = 4; all = @(\"Iliad\"; \"Odyssey\"; \"Emma\"; \"Hamlet\"))"]
    );
    // a context of one member is a list of one, as its topic is
    assert_eq!(
        rows("/books/*[::genre = \"novel\"] @| (::year)"),
        ["@(1815)"]
    );
    // threads that hold a value read their nodes all the same
    assert_eq!(rows("/books/* | ::title @| (::year | sum)"), ["1943"]);
}

#[test]
fn a_fold_reads_its_partitions_members_as_a_field_reads_their_records() {
    // the property of nodes
    assert_eq!(
        rows("/books/* | .g(::genre) @|{.g} %($.g; t = ::title)"),
        [
            "%(g = \"epic\"; t = @(\"Iliad\"; \"Odyssey\"))",
            "%(g = \"novel\"; t = @(\"Emma\"))",
            "%(g = \"tragedy\"; t = @(\"Hamlet\"))"
        ]
    );
    // and the field of records, which read so before
    assert_eq!(
        rows(
            "/books/* | %(t = ::title; g = ::genre) | .g($_:g) \
             @|{.g} %($.g; t = :t)"
        ),
        [
            "%(g = \"epic\"; t = @(\"Iliad\"; \"Odyssey\"))",
            "%(g = \"novel\"; t = @(\"Emma\"))",
            "%(g = \"tragedy\"; t = @(\"Hamlet\"))"
        ]
    );
    // one member of the partition is asked for by name
    assert_eq!(
        rows("/books/* | .g(::genre) @|{.g} %($.g; t = (::title | first))"),
        [
            "%(g = \"epic\"; t = \"Iliad\")",
            "%(g = \"novel\"; t = \"Emma\")",
            "%(g = \"tragedy\"; t = \"Hamlet\")"
        ]
    );
    assert_eq!(
        rows("/books/* | .g(::genre) @|{.g} %($.g; y = (::year | sum); m = max(--of=::year))"),
        [
            "%(g = \"epic\"; y = -1475; m = -725)",
            "%(g = \"novel\"; y = 1815; m = 1815)",
            "%(g = \"tragedy\"; y = 1603; m = 1603)"
        ]
    );
}

#[test]
fn an_aggregate_pushs_body_reads_every_member() {
    // `sum(::year)` in the body is `(::year | sum)` (ruling
    // 2026-11-04): the members' sum, where it was the first year
    assert_eq!(rows("/books/* | .y@(sum(::year)) | $.y @| first"), ["1943"]);
    // per partition of the selector
    assert_eq!(
        rows("/books/* | .g(::genre) | .y@{.g}(sum(::year)) | %($.g; $.y)"),
        [
            "%(g = \"epic\"; y = -1475)",
            "%(g = \"epic\"; y = -1475)",
            "%(g = \"novel\"; y = 1815)",
            "%(g = \"tragedy\"; y = 1603)"
        ]
    );
    assert_eq!(
        rows("/books/* | .g(::genre) | .t@{.g}(::title) | $.t"),
        [
            "@(\"Iliad\"; \"Odyssey\")",
            "@(\"Iliad\"; \"Odyssey\")",
            "@(\"Emma\")",
            "@(\"Hamlet\")"
        ]
    );
}

#[test]
fn a_reducers_of_and_a_key_are_read_on_each_member_inside_a_body() {
    // `--of=` inside a body: it was read on the first member once a
    // member, the first year four times (-3000) and the first year
    // as the greatest
    assert_eq!(
        rows("/books/* @| %(s = sum(--of=::year); m = max(--of=::year))"),
        ["%(s = 1943; m = 1815)"]
    );
    assert_eq!(rows("/books/* @| (sum(--of=::year))"), ["1943"]);
    assert_eq!(
        rows("/books/* | .y@(mean(--of=::year)) | $.y @| first"),
        ["485.75"]
    );
    // as the pipe's own command reads it, which was right
    assert_eq!(rows("/books/* @| sum(--of=::year)"), ["1943"]);
    // a key: the titles ordered by their own nodes' years (every
    // key was the first node's, the order unchanged)
    assert_eq!(
        rows("/books/* | ::title @| ($_ | sort_by(::year) | last)"),
        ["Emma"]
    );
}

#[test]
fn a_path_with_steps_starts_from_every_member() {
    // the books of both shelves, where the first shelf's two were
    // counted
    assert_eq!(
        rows_in(
            &shelves(),
            "/shelves/* @| %(n = (/books/* @| count); names = ::name)"
        ),
        ["%(n = 3; names = @(\"a\"; \"b\"))"]
    );
}

#[test]
fn a_windows_thread_reads_as_it_did() {
    // a window holds its members itself and is no body fed a context
    // as a whole: a projection at the head of a body forks a thread
    // a member, and `--of=` reads each
    assert_eq!(
        rows("/books/* @| window(2) | %(s = (::year | sum); t = sum(--of=::year))"),
        [
            "%(s = -750; t = -750)",
            "%(s = @(-750; -725); t = -1475)",
            "%(s = @(-725; 1815); t = 1090)",
            "%(s = @(1815; 1603); t = 3418)"
        ]
    );
}
