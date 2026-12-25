//! End-to-end tests: queries run through the engine against parsed
//! JSON documents.

use quarb_json::JsonAdapter;

const DOC: &str = r#"{
  "users": [
    { "name": "Alice", "age": 30, "admin": true },
    { "name": "Bob", "age": 17, "admin": false }
  ],
  "count": 2
}"#;

/// Run a query and return the node locations (JSON pointers), sorted.
fn nodes(query: &str) -> Vec<String> {
    let adapter = JsonAdapter::parse(DOC).unwrap();
    let mut got: Vec<String> = match quarb::run(query, &adapter).unwrap() {
        quarb::QueryResult::Nodes(ns) => ns.into_iter().map(|n| adapter.pointer(n)).collect(),
        quarb::QueryResult::Values(_) => panic!("expected nodes"),
    };
    got.sort();
    got
}

/// Run a projection query and return the values as strings, sorted.
fn values(query: &str) -> Vec<String> {
    let adapter = JsonAdapter::parse(DOC).unwrap();
    let mut got: Vec<String> = match quarb::run(query, &adapter).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    };
    got.sort();
    got
}

/// What a query's run tells beside its answer, each as its text.
fn diagnostics(query: &str) -> Vec<String> {
    let adapter = JsonAdapter::parse(DOC).unwrap();
    let run = quarb::Run::ambient();
    quarb::Query::parse(query, &adapter)
        .unwrap_or_else(|e| panic!("{query}: {e}"))
        .run(&adapter, &run)
        .unwrap_or_else(|e| panic!("{query}: {e}"))
        .diagnostics
        .iter()
        .map(|d| d.to_string())
        .collect()
}

/// Value expressions with path operands over JSON numbers.
#[test]
fn value_expressions() {
    let doc = r#"{"items": [
        {"price": 4, "qty": 3},
        {"price": 10, "qty": 2},
        {"price": 7}
    ]}"#;
    let adapter = JsonAdapter::parse(doc).unwrap();
    let vals = |q: &str| match quarb::run(q, &adapter).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    };
    // computed comparison over child values
    assert_eq!(vals("/items/*[/price:: * /qty:: > 15]/price::"), vec!["10"]);
    // a missing operand path is null, and null propagates
    assert_eq!(vals("/items/* | /price:: * /qty::"), vec!["12", "20", ""]);
    // div is always a float; idiv truncates
    assert_eq!(vals("/items/2 | /price:: idiv /qty::"), vec!["5"]);
    // a computed column, aggregated
    assert_eq!(
        vals("/items/* | .total(/price:: * /qty::) | $.total @| sum"),
        vec!["32"]
    );
}

#[test]
fn navigate_by_key_and_index() {
    assert_eq!(values("/users/1/name::"), vec!["Alice"]);
    assert_eq!(values("/count::"), vec!["2"]);
    assert_eq!(nodes("/users/2"), vec!["/users/2"]);
}

#[test]
fn descend_and_project() {
    // every user's name, anywhere in the document
    assert_eq!(values("//name::"), vec!["Alice", "Bob"]);
    assert_eq!(values("/users/*/age::"), vec!["17", "30"]);
}

#[test]
fn type_traits() {
    // string-valued nodes named "name"
    assert_eq!(
        nodes("//name<string>"),
        vec!["/users/1/name", "/users/2/name"]
    );
    // the list (its trait was `array` until 0.79: the user's ruling
    // of 2026-12-09, AS224, "we should use list consistently"), and
    // its kind with it; `:::type` stays the JSON type
    assert_eq!(nodes("/*<list>"), vec!["/users"]);
    assert_eq!(values("/users:kind"), vec!["list"]);
    assert_eq!(values(r#"/*[:kind = "list"]:name"#), vec!["users"]);
    assert_eq!(values("/users:::type"), vec!["array"]);
    // the old word matches nothing, and the run says which word it
    // is now (KIND_RENAMED), where it answered nothing in silence
    assert_eq!(nodes("/*<array>"), Vec::<String>::new());
    assert_eq!(
        diagnostics("/*<array>"),
        [
            "warning KIND_RENAMED (//*<array>): no node of this source carries the trait \
          'array': a list node carries 'list' since 0.79 ('<list>', and ':kind' answers \
          \"list\"). Spell it another way: qua man KIND_RENAMED"
        ]
    );
    assert_eq!(diagnostics("/*<list>"), Vec::<String>::new());
    // boolean values
    assert_eq!(
        nodes("//*<boolean>"),
        vec!["/users/1/admin", "/users/2/admin"]
    );
    // `scalar` umbrellas the primitive types, null included; a
    // container is never one: an object carries no trait at all,
    // so `<*>` leaves it out (it carried `object` until 0.80), and
    // a list carries `list`.
    assert_eq!(nodes("//*<scalar>"), nodes("//*<*><!list>"));
    // (the old word negated holds for every node, the lists among
    // them, and is told as the positive one is)
    assert_eq!(nodes("//*<*><!array>").len(), 8);
    assert_eq!(diagnostics("//*<*><!array>").len(), 1);
    assert_eq!(nodes("/*<scalar>"), vec!["/count"]);
    assert_eq!(nodes("/users/1/*<scalar>"), nodes("/users/1/*"));
}

/// JSONL: every non-empty line one value, the document their
/// array — the same queries as the equivalent JSON array.
#[test]
fn jsonl_parses_as_array() {
    let lines = "{\"name\": \"ada\", \"age\": 30}\n\n{\"name\": \"bob\", \"age\": 17}\n";
    let a = JsonAdapter::parse_lines(lines).unwrap();
    let vals = |q: &str| match quarb::run(q, &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    };
    assert_eq!(vals("/* @| count"), vec!["2"]);
    assert_eq!(vals("/*[::age >= 18]::name"), vec!["ada"]);
    // A malformed line is an error, not a skip.
    assert!(JsonAdapter::parse_lines("{\"a\": 1}\nnot json\n").is_err());
}

/// Dual exposure: a scalar-valued object field answers as a
/// property (`::age`) as well as a child (`/age::`); a
/// container-valued field answers only to navigation.
#[test]
fn scalar_fields_are_properties_too() {
    assert_eq!(values("/users/*::age"), vec!["17", "30"]);
    assert_eq!(values("/users/*[::age >= 18]::name"), vec!["Alice"]);
    // The two spellings agree.
    assert_eq!(values("/users/*::age"), values("/users/*/age::"));
    let doc = r#"{"services": [
        {"name": "web", "port": 8080},
        {"name": "db", "port": {"num": 5432, "proto": "tcp"}}
    ]}"#;
    let adapter = JsonAdapter::from_json_value(serde_json::from_str(doc).unwrap());
    let vals = |q: &str| match quarb::run(q, &adapter).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    };
    // A container-valued field answers only to navigation: db's
    // structured port projects to nothing (same as `/port::` on
    // it), and predicates pass it over — no error, no match.
    assert_eq!(vals("/services/*::port"), vec!["8080", ""]);
    assert_eq!(vals("/services/*[::port > 6000]::name"), vec!["web"]);
    // The shape-stable child spelling still reaches both shapes.
    assert_eq!(vals("/services/*/port::"), vec!["8080", ""]);
    assert_eq!(vals("/services/*/port/num::"), vec!["5432"]);
}

#[test]
fn predicates_over_json() {
    // users whose age >= 18, then their name (project the child value
    // with `::` inside the predicate)
    assert_eq!(values("/users/*[/age:: >= 18]/name::"), vec!["Alice"]);
    // admins only (bare `true` is a boolean literal)
    assert_eq!(values("/users/*[/admin:: = true]/name::"), vec!["Alice"]);
}

#[test]
fn resolve_json_ref() {
    const REF: &str = r##"{
      "definitions": { "address": { "city": "London", "zip": "SW1" } },
      "user": { "name": "Alice", "home": { "$ref": "#/definitions/address" } }
    }"##;
    let adapter = JsonAdapter::parse(REF).unwrap();

    let vals = |q: &str| match quarb::run(q, &adapter).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|n| adapter.pointer(*n)).collect(),
    };

    // follow the $ref, then read a field of the target
    assert_eq!(vals("//home::\"$ref\"-->/city::"), vec!["London"]);
    assert_eq!(vals("//home::\"$ref\"-->/zip::"), vec!["SW1"]);
    // the resolution lands on the definitions/address node
    assert_eq!(vals("//home::\"$ref\"-->"), vec!["/definitions/address"]);
}

#[test]
fn metadata_and_aggregation() {
    assert_eq!(values("/users:::length"), vec!["2"]);
    assert_eq!(values("/users/1/name:::type"), vec!["string"]);
    // total age across users
    assert_eq!(values("/users/*/age:::type"), vec!["number", "number"]);
    assert_eq!(values("/users/*/age:: @| sum"), vec!["47"]);
}

/// A correlated join over JSON, where the join keys are *children*
/// (fields), not properties — reachable only because `$$` can
/// navigate. Ada has limit 100, Bo limit 500; order-1 (amount 200)
/// exceeds its own user Ada's limit, order-2 (amount 300) does not
/// exceed Bo's 500. Both conditions must bind to the same user.
#[test]
fn correlated_join_navigates_from_context() {
    let doc = r#"{
      "users": [
        { "id": 1, "limit": 100 },
        { "id": 2, "limit": 500 }
      ],
      "orders": [
        { "uid": 1, "amount": 200 },
        { "uid": 2, "amount": 300 }
      ]
    }"#;
    let adapter = JsonAdapter::parse(doc).unwrap();
    let vals = |q: &str| match quarb::run(q, &adapter).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    };
    let join = "/orders/* <=> /users/*\
        [/id:: = $$0/uid:: && $$0/amount:: > /limit::] | /amount::";
    assert_eq!(vals(join), vec!["200"]);
    // stacked brackets share the binding, so identical result
    let stacked = "/orders/* <=> /users/*\
        [/id:: = $$0/uid::][$$0/amount:: > /limit::] | /amount::";
    assert_eq!(vals(stacked), vec!["200"]);
}

/// A key that begins with `@` (kaiv canonicalizes array namespaces
/// this way) navigates as an ordinary step name after `/` or `//`.
#[test]
fn at_leading_step_names() {
    let doc = r#"{ "@servers": [ {"host": "web1"}, {"host": "web2"} ] }"#;
    let adapter = JsonAdapter::parse(doc).unwrap();
    let vals = |q: &str| match quarb::run(q, &adapter).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    };
    assert_eq!(vals("/@servers/*/host::"), vec!["web1", "web2"]);
    assert_eq!(vals("//@servers/*/host::"), vec!["web1", "web2"]);
    // the `@|` aggregation sigil is unaffected
    assert_eq!(vals("/@servers/*/host:: @| join(\",\")"), vec!["web1,web2"]);
}

/// The correlation keeps its witness: `$*k` in pipeline commands
/// projects the joined side into output (`SELECT a.x, b.y`).
#[test]
fn join_projection() {
    let doc = r#"{"users": [{"id": 1, "name": "Ada"}, {"id": 2, "name": "Bo"}],
                  "orders": [{"uid": 1, "amt": 30}, {"uid": 2, "amt": 45}, {"uid": 1, "amt": 99}]}"#;
    let adapter = JsonAdapter::parse(doc).unwrap();
    let got = match quarb::run(
        "/orders/* <=> /users/*[/id:: = $$0/uid::] | %(who = $$1/name::; amt = /amt::)",
        &adapter,
    )
    .unwrap()
    {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        _ => panic!("expected values"),
    };
    assert_eq!(
        got,
        vec![
            "%(who = \"Ada\"; amt = 30)",
            "%(who = \"Bo\"; amt = 45)",
            "%(who = \"Ada\"; amt = 99)"
        ]
    );
}

/// An array of scalars is one list-valued property of its object
/// (the shape a page's tags have): read whole, spread by `| ...`,
/// resolved per element by a declared ref. An array holding a
/// container stays navigation-only, and the child spelling is
/// unchanged either way.
#[test]
fn scalar_arrays_are_list_properties() {
    let doc = r#"{"entries": [
        {"w": "дом",  "marks": ["①", "②"]},
        {"w": "стол", "marks": []},
        {"w": "еда",  "marks": [{"x": 1}]},
        {"w": "нож",  "marks": ["①", {"x": 1}]}
    ]}"#;
    let a = JsonAdapter::parse(doc).unwrap();
    let vals = |q: &str| -> Vec<String> {
        match quarb::run(q, &a).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect(),
            quarb::QueryResult::Nodes(_) => panic!("expected values"),
        }
    };
    assert_eq!(
        vals(r#"/entries/*[::w = "дом"]::marks"#),
        vec![r#"@("①"; "②")"#]
    );
    assert_eq!(vals(r#"/entries/*[::w = "стол"]::marks"#), vec!["@()"]);
    assert_eq!(vals(r#"/entries/*[::w = "еда"]::marks"#), vec!["null"]);
    assert_eq!(vals(r#"/entries/*[::w = "нож"]::marks"#), vec!["null"]);
    // spread to one value per element
    assert_eq!(
        vals(r#"/entries/*[::w = "дом"]::marks | ..."#),
        vec![r#""①""#, r#""②""#]
    );
    // the child spelling reads the same elements
    assert_eq!(
        vals(r#"/entries/*[::w = "дом"]/marks/*::"#),
        vec![r#""①""#, r#""②""#]
    );
    // an empty list is falsy
    assert_eq!(vals(r#"/entries/*[::marks]::w"#), vec![r#""дом""#]);
}

/// The property reading (`json2`): objects and arrays are nodes, a
/// scalar is a value a projection reads and never a node; an array
/// of scalars is one list-valued property; a mixed array stays a
/// node whose `::` lists its scalars; a scalar root rides the root.
#[test]
fn property_reading() {
    use quarb_json::Reading;
    let doc = r##"{"server": {"port": 8080, "host": "x", "tags": ["a", "b"], "n": null},
                 "users": [{"name": "Kitty", "age": 21}, {"name": "Tom", "age": 12}],
                 "mixed": [1, {"x": 2}, "s"],
                 "ref": {"$ref": "#/users/0"}}"##;
    let a = JsonAdapter::parse_as(doc, Reading::Property).unwrap();
    let run = |q: &str| -> Vec<String> {
        match quarb::run(q, &a).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
            quarb::QueryResult::Nodes(ns) => ns.into_iter().map(|n| a.pointer(n)).collect(),
        }
    };
    // Containers are the nodes; the root is one of them.
    assert_eq!(
        run("*//*"),
        [
            "/", "/server", "/users", "/users/1", "/users/2", "/mixed", "/mixed/2", "/ref"
        ]
    );
    // A scalar is not a node: no `port`, no `<string>`.
    assert_eq!(run("//port @| count"), ["0"]);
    assert_eq!(run("//*<scalar> @| count"), ["0"]);
    // It is a property; null answers as null; a scalar array is a list.
    assert_eq!(
        run("/server | %(::port; ::host; ::tags; ::n)"),
        [r#"%(port = 8080; host = "x"; tags = @("a"; "b"); n = null)"#]
    );
    assert_eq!(run("//*[::age > 15]::name"), ["Kitty"]);
    // A mixed array: a node for the container, its scalars as `::`.
    assert_eq!(run("/mixed::"), ["1, s"]);
    assert_eq!(run("/mixed/*::x"), ["2"]);
    // Each scalar item is the list node's property under its
    // one-based name, the name `:props` lists it by: it reads, where
    // it answered null. The container item is a child, no property.
    assert_eq!(run("/mixed::1"), ["1"]);
    assert_eq!(run("/mixed::3"), ["s"]);
    // (a null prints empty here)
    assert_eq!(run("/mixed::2"), [""]);
    assert_eq!(run("/mixed::4"), [""]);
    assert_eq!(run(r#"/mixed::"01""#), [""]);
    // the whole-row record reads each scalar item it names. The
    // container item is a child node and no property (the user's
    // ruling of 2026-12-22, L103: "no nodes in | %, only
    // properties"): it was listed among the names and stood in the
    // record as a null.
    // (under the property reading a mixed list projects its scalar
    // items as a list: that is its default projection, the property
    // with the empty name, first among the names and in the record;
    // the user's ruling of 2026-12-22 on the digests, AT3)
    assert_eq!(run("/mixed | :props"), [", 1, 3"]);
    assert_eq!(
        run("/mixed | %"),
        [r#"%("" = @(1; "s"); "1" = 1; "3" = "s")"#]
    );
    // Length counts fields and children alike; the ref still resolves.
    assert_eq!(run("/server:::length"), ["4"]);
    assert_eq!(run(r##"/ref::"$ref"-->::name"##), ["Kitty"]);
    // Roots that are values.
    let l = JsonAdapter::parse_as("[1, 2, 3]", Reading::Property).unwrap();
    match quarb::run("::", &l).unwrap() {
        quarb::QueryResult::Values(vs) => assert_eq!(vs[0].to_string(), "1, 2, 3"),
        _ => panic!(),
    }
    let s = JsonAdapter::parse_as("42", Reading::Property).unwrap();
    match quarb::run("::", &s).unwrap() {
        quarb::QueryResult::Values(vs) => assert_eq!(vs[0].to_string(), "42"),
        _ => panic!(),
    }
    // The node reading is untouched.
    let n = JsonAdapter::parse(doc).unwrap();
    match quarb::run("//port @| count", &n).unwrap() {
        quarb::QueryResult::Values(vs) => assert_eq!(vs[0].to_string(), "1"),
        _ => panic!(),
    }
}
