//! Reflection tests: Quarb queries run against the arbor of a parsed
//! Quarb query (spec: Reflection — The Query Arbor).

use quarb::reflect::QueryArbor;
use quarb::{QueryResult, Value};

const QUERY: &str = "/row[::Age > 30 || /orders] | .Pclass(::Pclass) \
                     @|{.Pclass} mean | .mean-age | %. @| sort_by($.mean-age)";

fn arbor() -> QueryArbor {
    QueryArbor::parse(QUERY).unwrap()
}

fn values(q: &str) -> Vec<Value> {
    match quarb::run(q, &arbor()).unwrap() {
        QueryResult::Values(vs) => vs,
        QueryResult::Nodes(_) => panic!("expected values"),
    }
}

fn locators(q: &str) -> Vec<String> {
    let a = arbor();
    match quarb::run(q, &a).unwrap() {
        QueryResult::Nodes(ns) => ns.into_iter().map(|n| a.locator(n)).collect(),
        QueryResult::Values(_) => panic!("expected nodes"),
    }
}

#[test]
fn structure_and_locators() {
    assert_eq!(locators("/query/branch/step"), vec!["/query/branch/step"]);
    // two pipelines-of-commands: the pipeline node groups them
    assert_eq!(
        locators("/query/pipeline/*").len(),
        5 // push(.Pclass), agg(mean, group .Pclass), push, recall, agg(sort_by)
    );
    // same-kind siblings disambiguate positionally
    assert_eq!(
        locators("//agg"),
        vec!["/query/pipeline/agg[1]", "/query/pipeline/agg[2]"]
    );
}

#[test]
fn spellings_are_query_syntax() {
    // the step's axis and matcher read as written
    assert_eq!(values("//step[1]::axis"), vec![Value::Str("/".to_string())]);
    assert_eq!(
        values("//step[1]::matcher"),
        vec![Value::Str("row".to_string())]
    );
    // comparison operators keep their spelling
    assert_eq!(values("//compare::op"), vec![Value::Str(">".to_string())]);
    // register references too
    assert_eq!(
        values("//recall::ref @| sort"),
        vec![
            Value::Str("$.mean-age".to_string()),
            Value::Str("%.".to_string()),
        ]
    );
}

#[test]
fn default_projections() {
    // bare `::` on a func/agg is its name, on a literal its value
    assert_eq!(
        values("//cmd:: || //agg:: @| sort"),
        vec![
            Value::Str("mean".to_string()),
            Value::Str("sort_by".to_string()),
        ]
    );
    assert_eq!(values("//literal::"), vec![Value::Int(30)]);
}

#[test]
fn predicates_reflect() {
    // the or-branch: a compare and a bare truthy path
    assert_eq!(values("//or @| count"), vec![Value::Int(1)]);
    assert_eq!(values("//or/compare @| count"), vec![Value::Int(1)]);
    assert_eq!(
        values("//or/path/step::matcher"),
        vec![Value::Str("orders".to_string())]
    );
}

#[test]
fn source_metadata_and_introspection_aggregates() {
    assert_eq!(values("^:::query"), vec![Value::Str(QUERY.to_string())]);
    // "how many commands does this query run?"
    assert_eq!(values("/query/pipeline/* @| count"), vec![Value::Int(5)]);
    // "does it use any descendant steps?" — no
    assert_eq!(
        values("//step[::axis = \"//\"] @| count"),
        vec![Value::Int(0)]
    );
}

#[test]
fn malformed_query_is_an_error() {
    assert!(QueryArbor::parse("/row[").is_err());
    assert!(QueryArbor::parse("").is_err());
}

#[test]
fn recall_resolution_is_scope_aware() {
    let vals = |src: &str, q: &str| -> Vec<Value> {
        let a = QueryArbor::parse(src).unwrap();
        match quarb::run(q, &a).unwrap() {
            QueryResult::Values(vs) => vs,
            QueryResult::Nodes(_) => panic!("expected values"),
        }
    };
    // A site buried in a subcontext body binds the *inner* scope:
    // the outer `$.2` numbers past it to `.b`, while the body's own
    // `$.tmp` still resolves inside.
    let src = r#"/row | .s(/y | .tmp(::z * 1) | $.tmp) | .b(::w * 1) | %(n = $.2)"#;
    assert_eq!(
        vals(src, "//recall[::ref = \"$.2\"]::ref-->::name"),
        vec![Value::Str("b".to_string())]
    );
    assert_eq!(
        // (a regula's spelling as a text takes single quotes: in
        // double quotes `$.tmp` is the regula's expansion)
        vals(src, "//recall[::ref = '$.tmp']::ref-->::name"),
        vec![Value::Str("tmp".to_string())]
    );
    // `$.` means the latest preceding site *in scope* — the
    // subcontext itself, not the last site inside its body.
    let src = r#"/row | .s(/y | .tmp(::z * 1) | $.tmp) | %(z = $.)"#;
    assert_eq!(
        vals(src, "//recall[::ref = \"$.\"]::ref-->::name @| last"),
        vec![Value::Str("s".to_string())]
    );
    // The capsa is shared: `$.d` inside the body is the push the
    // enclosing pipeline made, and resolves to it.
    let src = r#"/row | .d(::dept * 1) | .m(^/row[::dept = $.d] @| count) | $.m"#;
    assert_eq!(
        vals(src, "//recall[::ref = '$.d']::ref-->::name"),
        vec![Value::Str("d".to_string())]
    );
    // `$$1` inside a subcontext body of a correlated query means
    // the join's first entry (/b/*), not the body's own branches:
    // the context ref resolves to the /b/* branch (one deduped
    // node — before the fix the inner one resolved to /c/*).
    let src = r#"/a/* <=> /b/*[::x = $$0::x] | .s(/c/*[::y = $$1::y] @| count) | $.s"#;
    assert_eq!(
        vals(src, "//context[::index = 1]::index-->/step[1]::matcher"),
        vec![Value::Str("b".to_string())]
    );
}

#[test]
fn recalls_resolve_to_expr_push_sites() {
    // Expression pushes bind a regula at runtime exactly as plain
    // pushes and named subcontexts do, so they must count as
    // definition sites — both for name lookup and `$.N` numbering.
    let a = QueryArbor::parse(r#"/row | .total(::price * ::qty) | %(t = $.total)"#).unwrap();
    let resolved = match quarb::run("//recall::ref-->::name", &a).unwrap() {
        QueryResult::Values(vs) => vs,
        QueryResult::Nodes(_) => panic!("expected values"),
    };
    assert_eq!(resolved, vec![Value::Str("total".to_string())]);

    let a = QueryArbor::parse(r#"/row | .a(::x * 1) | .b(::y) | %(n = $.1)"#).unwrap();
    let resolved = match quarb::run("//recall::ref-->::name", &a).unwrap() {
        QueryResult::Values(vs) => vs,
        QueryResult::Nodes(_) => panic!("expected values"),
    };
    assert_eq!(resolved, vec![Value::Str("a".to_string())]);
}

/// A reflected group's `min` and `max` are the bounds of its count
/// brace wherever it stands among the braces: they were read off the
/// first brace, so a budget written first reflected a minimum of 0
/// and no maximum.
#[test]
fn a_reflected_groups_bounds_are_its_count_braces() {
    let bounds = |q: &str| -> Vec<String> {
        let a = QueryArbor::parse(q).unwrap();
        match quarb::run("//group | @(::min; ::max)", &a).unwrap() {
            QueryResult::Values(vs) => vs.iter().map(Value::to_quarb).collect(),
            QueryResult::Nodes(_) => panic!("{q}: expected values"),
        }
    };
    assert_eq!(bounds("/a(->e){1;3}{;300_EUR}"), ["@(1; 3)"]);
    assert_eq!(bounds("/a(->e){;300_EUR}{1;3}?"), ["@(1; 3)"]);
    assert_eq!(bounds("/a(->e){;300_EUR}"), ["@(0; null)"]);
    assert_eq!(bounds("/a(->e)+"), ["@(1; null)"]);
}

/// `++?` on a reflected node (ruling 2026-11-21: "yes, ++? takes a
/// node, go ahead"): a property the node's kind allows is written
/// where the node does not carry it and left as the node has it where
/// it does; a property the kind does not know is refused naming the
/// kind, as under `++` and `++!`. Until 0.73 a node on the left of
/// `++?` was refused ("a node takes '++!' or '++'").
#[test]
fn the_keeping_concatenation_fills_what_a_node_lacks() {
    let a = QueryArbor::parse("/a(/b)+(/c){1;5}").unwrap();
    let forms = |q: &str| -> Vec<String> {
        match quarb::run(q, &a).unwrap_or_else(|e| panic!("{q}: {e}")) {
            QueryResult::Values(vs) => vs.iter().map(Value::to_quarb).collect(),
            QueryResult::Nodes(_) => panic!("{q}: expected values"),
        }
    };
    let refused = |q: &str| quarb::run(q, &a).unwrap_err().to_string();
    // the unbounded group is bounded, the written bound stays
    assert_eq!(
        forms("//group | $_ ++? %(max = 3)"),
        ["q((/b){1;3})", "q((/c){1;5})"]
    );
    // beside it: `++!` overwrites both, `++` refuses the carried one
    assert_eq!(
        forms("//group | $_ ++! %(max = 3)"),
        ["q((/b){1;3})", "q((/c){1;3})"]
    );
    assert_eq!(
        refused("//group | $_ ++ %(max = 3)"),
        "refused: ++: a group node carries 'max' already; '++!' overwrites it"
    );
    // a property every node of the kind carries is never changed
    assert_eq!(
        forms("//step | $_ ++? %(axis = \"//\")"),
        ["q(/a)", "q(/b)", "q(/c)"]
    );
    assert_eq!(
        forms("//group | $_ ++? %(max = 3; min = 0)"),
        ["q((/b){1;3})", "q((/c){1;5})"]
    );
    // a property the kind does not know
    assert_eq!(
        refused("//step | $_ ++? %(nope = 1)"),
        "refused: ++?: a step node has no property 'nope'"
    );
}

/// A fold's node holds the fold's own text as its form, the selector
/// in it (a defect on the list of 2026-11-29: "the fold's reflection
/// node prints its form without the selector"). The form was the
/// command's text after a bare pipe, `@| count`, so a form spliced
/// back lost the partition.
#[test]
fn a_folds_form_holds_its_selector() {
    let vals = |src: &str, q: &str| -> Vec<String> {
        let a = QueryArbor::parse(src).unwrap();
        match quarb::run(q, &a).unwrap() {
            QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
            QueryResult::Nodes(_) => panic!("expected values"),
        }
    };
    let src = "/row | .g(::dept) @|{.g} count";
    assert_eq!(
        vals(src, "/query/pipeline/*[::group]::form"),
        ["@|{.g} count"]
    );
    assert_eq!(vals(src, "/query/pipeline/*[::group]::group"), [".g"]);
    assert_eq!(vals(src, "/query/pipeline/*[::group]:name"), ["agg"]);
    // a record folded by a property push in the selector
    let src = "/row @|{.::dept} %($.dept; n = count)";
    assert_eq!(
        vals(src, "/query/pipeline/*[::group]::form"),
        ["@|{.dept} %($.dept; n = count)"]
    );
    // the query's own form carries it, as it did
    assert_eq!(
        vals(src, "/query::form"),
        ["/row | .dept(::dept) @|{.dept} %($.dept; n = count)"]
    );
}
