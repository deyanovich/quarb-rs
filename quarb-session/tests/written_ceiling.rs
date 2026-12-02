//! The trace of a walk under a written ceiling agrees with the
//! answer: the tracer's own walk runs to the ceiling the query
//! writes, above the quantifier bound as below it (the user's ruling
//! of 2026-11-28; the walk's rule). It stopped at the bound, 32
//! rounds, whatever was written.
use quarb_session::doc::Doc;

/// A book nested `depth` parts deep.
fn book(depth: usize) -> Doc {
    let mut text = String::from(r#"{"book": "#);
    for _ in 0..depth {
        text.push_str(r#"{"part": "#);
    }
    text.push_str("{}");
    for _ in 0..depth {
        text.push('}');
    }
    text.push('}');
    Doc::parse(&text, "json").unwrap()
}

/// The deepest iteration the trace of `query` films.
fn deepest(doc: &Doc, query: &str) -> i64 {
    let payload = doc
        .trace(query, None, &quarb::trace::Options::default())
        .unwrap_or_else(|e| panic!("{query}: {e}"));
    payload
        .snapshots
        .iter()
        .filter_map(|s| s.iter)
        .max()
        .unwrap_or_else(|| panic!("{query}: no iteration filmed"))
}

#[test]
fn a_trace_walks_to_the_written_ceiling() {
    let doc = book(45);
    // above the bound: the ceiling is the limit
    assert_eq!(deepest(&doc, "/book(/part){1;40}"), 40);
    // past the data: the book's own depth
    assert_eq!(deepest(&doc, "/book(/part){1;700}"), 45);
    // inside the bound, as before
    assert_eq!(deepest(&doc, "/book(/part){1;20}"), 20);
    // an open form the data ends inside the bound, as before (the
    // tracer checks its positions against the evaluator's: over the
    // deep book the open form is refused at the bound and has no
    // trace, and a trace cut at the bound under a written ceiling
    // would have none either)
    assert_eq!(deepest(&book(20), "/book(/part)+"), 20);
}
