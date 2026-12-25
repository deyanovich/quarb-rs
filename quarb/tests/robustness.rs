//! The engine on inputs that used to crash or answer wrongly: deep
//! documents through the node serializers, a glob with an empty
//! literal over non-ASCII text, arithmetic that leaves the floats,
//! and the arguments that used to default silently.

use quarb::{ArborAdapter, NodeId, QueryResult, Value};

/// A chain `depth` nodes deep, every node named `a`, the last one
/// carrying a value.
struct Chain(u64);

impl ArborAdapter for Chain {
    fn root(&self) -> NodeId {
        NodeId(0)
    }
    fn children(&self, node: NodeId) -> Vec<NodeId> {
        if node.0 < self.0 {
            vec![NodeId(node.0 + 1)]
        } else {
            vec![]
        }
    }
    fn name(&self, node: NodeId) -> Option<String> {
        (node.0 > 0).then(|| "a".to_string())
    }
    fn parent(&self, node: NodeId) -> Option<NodeId> {
        (node.0 > 0).then(|| NodeId(node.0 - 1))
    }
    fn default_value(&self, node: NodeId) -> Option<Value> {
        (node.0 == self.0).then(|| Value::Str("leaf".into()))
    }
}

fn values(q: &str, a: &impl ArborAdapter) -> Vec<Value> {
    match quarb::run(q, a).unwrap() {
        QueryResult::Values(v) => v,
        other => panic!("{other:?}"),
    }
}

#[test]
fn deep_documents_serialize_without_recursion() {
    let deep = Chain(60_000);
    let json = values("/a | json", &deep);
    assert!(matches!(&json[0], Value::Str(s) if s.ends_with("\"leaf\"}") || s.contains("leaf")));
    let xml = values("/a | xml", &deep);
    assert!(matches!(&xml[0], Value::Str(s) if s.starts_with("<a><a>") && s.ends_with("</a></a>")));
}

/// A few values under one root, for the scalar cases.
struct Items(Vec<Value>);

impl ArborAdapter for Items {
    fn root(&self) -> NodeId {
        NodeId(0)
    }
    fn children(&self, node: NodeId) -> Vec<NodeId> {
        if node.0 == 0 {
            (1..=self.0.len() as u64).map(NodeId).collect()
        } else {
            vec![]
        }
    }
    fn name(&self, node: NodeId) -> Option<String> {
        (node.0 > 0 && node.0 as usize <= self.0.len()).then(|| "item".to_string())
    }
    fn parent(&self, node: NodeId) -> Option<NodeId> {
        (node.0 > 0 && node.0 as usize <= self.0.len()).then_some(NodeId(0))
    }
    fn default_value(&self, node: NodeId) -> Option<Value> {
        self.0.get(node.0 as usize - 1).cloned()
    }
}

#[test]
fn a_glob_with_an_empty_literal_steps_by_character() {
    let a = Items(vec![Value::Str("письма".into()), Value::Str("abc".into())]);
    assert_eq!(values("/item[:: == *\"\"] @| count", &a), [Value::Int(2)]);
}

#[test]
fn an_overflowing_float_is_inf_and_json_stays_valid() {
    // Overflow is inf, as IEEE 754 has it (spec: the float values);
    // JSON, which cannot spell it, writes null.
    let a = Items(vec![Value::Float(1e308)]);
    assert_eq!(values("= 1e308 * 10", &a), [Value::Float(f64::INFINITY)]);
    assert_eq!(
        values("= 1e308 * 10 @| json", &a),
        [Value::Str("[null]".into())]
    );
    assert_eq!(
        values("/item | %(x = :: * 10) @| json", &a),
        [Value::Str("[{\"x\": null}]".into())]
    );
}

#[test]
fn unique_dedupes_under_the_value_comparison() {
    // Distinct as sort sees them: null, "a", and 1 (which 1.0 meets).
    let a = Items(vec![
        Value::Null,
        Value::Str("a".into()),
        Value::Int(1),
        Value::Float(1.0),
    ]);
    assert_eq!(values("/item:: @| unique @| count", &a), [Value::Int(3)]);
}

#[test]
fn a_text_where_an_integer_is_due_refuses() {
    let a = Items(vec![Value::Str("x".into())]);
    let err = quarb::run("/item:: | pad(\"5\")", &a).unwrap_err();
    assert!(
        err.kind() == quarb::error::Kind::Refused && err.message().contains("must be an integer"),
        "{err}"
    );
    let n = Items(vec![Value::Float(2.345)]);
    let err = quarb::run("/item:: | round(\"2\")", &n).unwrap_err();
    assert!(
        err.kind() == quarb::error::Kind::Refused && err.message().contains("digits"),
        "{err}"
    );
    // a whole float is its integer, and one with a fraction is
    // refused by its value (ruling 2026-11-24)
    assert_eq!(values("/item:: | round(2.0)", &n), [Value::Float(2.35)]);
    let err = quarb::run("/item:: | round(2.5)", &n).unwrap_err();
    assert!(
        err.message()
            .contains("round: operand 1 takes a whole number: 2.5 has a fraction"),
        "{err}"
    );
}

#[test]
fn an_unknown_unit_operand_is_refused() {
    // once a silent null; since draft 161 the operand must name a
    // unit the query knows (spec: The conversion)
    let a = Items(vec![Value::Str("3 km".into())]);
    let e = quarb::run("/item:: | convert(\"furlongs-per-fortnight\")", &a)
        .unwrap_err()
        .to_string();
    assert!(e.contains("no unit 'furlongs-per-fortnight'"), "{e}");
}

#[test]
fn has_node_answers_false_for_a_foreign_id_without_a_panic_message() {
    let a = Items(vec![Value::Int(1)]);
    assert!(!a.has_node(NodeId(99)));
    assert!(a.has_node(NodeId(1)));
}

/// An adapter that answers through the engine: its listing runs a
/// query of its own (as the model's tree identities do).
struct Nest(Items);

impl ArborAdapter for Nest {
    fn root(&self) -> NodeId {
        NodeId(0)
    }
    fn children(&self, node: NodeId) -> Vec<NodeId> {
        if node.0 == 0 {
            // A refusal the outer run recorded before the nested
            // run begins must survive it.
            quarb::record_refusal("outer refusal".into());
            let inner = quarb::run("/item @| count", &self.0).expect("the nested run answers");
            assert!(matches!(inner, QueryResult::Values(v) if v == [Value::Int(2)]));
        }
        self.0.children(node)
    }
    fn name(&self, node: NodeId) -> Option<String> {
        self.0.name(node)
    }
    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.0.parent(node)
    }
    fn default_value(&self, node: NodeId) -> Option<Value> {
        self.0.default_value(node)
    }
}

#[test]
fn a_nested_run_leaves_the_outer_run_its_state() {
    let a = Nest(Items(vec![Value::Int(1), Value::Int(2)]));
    let err = quarb::run("/item @| count", &a).unwrap_err();
    assert!(
        err.kind() == quarb::error::Kind::Refused && err.message() == "outer refusal",
        "{err}"
    );
}

/// An adapter whose listing asks the engine what `now()` is: the
/// nested run must answer with the outer run's instant.
struct Clock(Items, std::cell::Cell<Option<Value>>);

impl ArborAdapter for Clock {
    fn root(&self) -> NodeId {
        NodeId(0)
    }
    fn children(&self, node: NodeId) -> Vec<NodeId> {
        if node.0 == 0 {
            let inner = quarb::run("= now()", &self.0).expect("the nested run answers");
            if let QueryResult::Values(v) = inner {
                self.1.set(v.into_iter().next());
            }
        }
        self.0.children(node)
    }
    fn name(&self, node: NodeId) -> Option<String> {
        self.0.name(node)
    }
    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.0.parent(node)
    }
    fn default_value(&self, node: NodeId) -> Option<Value> {
        self.0.default_value(node)
    }
}

#[test]
fn a_nested_run_inherits_the_outer_run_options() {
    let a = Clock(Items(vec![Value::Int(1)]), std::cell::Cell::new(None));
    let run = quarb::Run {
        now: Some((86_400, 0)),
        ..Default::default()
    };
    let out = quarb::Query::parse("/item | (now())", &a)
        .unwrap()
        .run(&a, &run)
        .unwrap();
    let outer = match out.result {
        QueryResult::Values(v) => v,
        _ => panic!("values"),
    };
    assert_eq!(outer[0].to_string(), "1970-01-02T00:00:00Z");
    assert_eq!(a.1.take(), Some(outer[0].clone()));
    // Outside any run, the plain entry binds no instant: null.
    assert_eq!(values("= now()", &a.0), [Value::Null]);
}

#[test]
fn a_run_overrides_the_adapter_quantifier_bound() {
    // A chain of five; `/a(/a){2;}` — an exact walk, its floor
    // above one — under a bound of 2 still has edges to take when
    // the rounds run out, so the closure would be silently
    // incomplete: refused out loud. Under the adapter's own bound
    // (32) it completes.
    let a = Chain(5);
    let tight = quarb::Run {
        quantifier_bound: Some(2),
        ..Default::default()
    };
    let q = quarb::Query::parse("/a(/a){2;} @| count", &a).unwrap();
    let err = q.run(&a, &tight).unwrap_err();
    assert!(err.to_string().contains("quantifier"), "{err}");
    let out = q.run(&a, &quarb::Run::default()).unwrap();
    assert!(matches!(out.result, QueryResult::Values(v) if v == [Value::Int(3)]));
    // the backtick command is retired: the shell is an environment mount
    let err = quarb::Query::parse("/a:: | `true`", &a).unwrap_err();
    assert!(err.to_string().contains("sh=shell:"), "{err}");
}

#[test]
fn a_refusal_carries_its_code_and_site() {
    // Spec: Diagnostics. A refusal is an error whose code names the
    // rule that declined the query; a syntax error is SYNTAX; the
    // site names what raised it; the message is the displayed one.
    let a = Chain(5);
    let tight = quarb::Run {
        quantifier_bound: Some(2),
        ..Default::default()
    };
    let q = quarb::Query::parse("/a(/a){2;} @| count", &a).unwrap();
    let err = q.run(&a, &tight).unwrap_err();
    assert_eq!(err.code(), "QUANTIFIER_BOUND");
    assert_eq!(err.site(), "round 2");
    let d = err.diagnostic();
    assert_eq!(d.severity, quarb::Severity::Error);
    assert!(
        d.line()
            .starts_with("error QUANTIFIER_BOUND (round 2): refused: quantifier bound reached"),
        "{}",
        d.line()
    );
    let syntax = quarb::Query::parse("/a(/a){2;3", &a).unwrap_err();
    assert_eq!(syntax.code(), "SYNTAX");
    assert_eq!(syntax.site(), "query");
    // An answered run carries no diagnostics yet (nothing warns).
    let ok = quarb::Query::parse("/a(/a)+ @| count", &a)
        .unwrap()
        .run(&a, &quarb::Run::default())
        .unwrap();
    assert!(ok.diagnostics.is_empty());
}

/// A count read from the query must not size an allocation without
/// a bound (the review of 2026-11-23): each of these three ended the
/// process, by memory or by the stack, and is a refusal.
#[test]
fn a_querys_own_numbers_do_not_end_the_process() {
    let none = Chain(0);
    let refused = |q: &str| -> String {
        match quarb::run(q, &none) {
            Ok(v) => panic!("{}: expected a refusal, got {v:?}", &q[..q.len().min(60)]),
            Err(e) => e.to_string(),
        }
    };
    // a draw with replacement asked for 800 GB of positions (a
    // seed is given: the library has no clock to draw one from)
    let e = refused("= @(1; 2; 3) | ... @| sample(100000000000; --replace --seed=1) @| count");
    assert!(
        e.contains("100000000000 draws are past the 10000000 one expression may fork"),
        "{e}"
    );
    // the share is a count too
    let e =
        refused("= @(1; 2; 3) | ... @| sample(--share=4000000000000 --replace --seed=1) @| count");
    assert!(e.contains("draws are past the 10000000"), "{e}");
    // a draw within the bound answers
    assert_eq!(
        values(
            "= @(1; 2; 3) | ... @| sample(5; --replace --seed=1) @| count",
            &none
        ),
        [Value::Int(5)]
    );
    // one start of the skip-grams grows with the skips allowed: the
    // bound is asked as the grams are made, not between two starts
    let e = refused("= @(1..200) | skipgrams(8; 40) | count");
    assert!(
        e.contains("skipgrams(8; 40): the grams would hold more than 16777216 values"),
        "{e}"
    );
    assert_eq!(
        values("= @(1..6) | skipgrams(2; 1) | count", &none),
        [Value::Int(9)]
    );
    // a value read through brackets nests one node per bracket
    for chain in [
        format!("= @(1){}", "[1]".repeat(6000)),
        format!("^ | words{}", "[1]".repeat(6000)),
    ] {
        let e = refused(&chain);
        assert!(
            e.contains("a value is read through more than 5000 brackets and fields in a row"),
            "{e}"
        );
    }
    assert_eq!(values("= @(@(@(7)))[1][1][1]", &none), [Value::Int(7)]);
}
