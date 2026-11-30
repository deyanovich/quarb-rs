//! A bracket glued to a command after the aggregation pipe is
//! refused with its two spellings, the one most likely meant first.
//! A command whose input is a table answers one table in one thread:
//! a selection of threads keeps it whole, and the read inside the
//! answer is what cuts it (`@| melt(…) @| [..3]` printed the whole
//! table where three rows were wanted, and the refusal named that
//! spelling first: lang's finding of 2026-11-28). A command over the
//! stream answers threads, and the selection among them stays first.

fn doc() -> quarb_json::JsonAdapter {
    quarb_json::JsonAdapter::parse(r#"{"rows":[{"k":"a","x":1},{"k":"b","x":3}]}"#).unwrap()
}

fn refused(q: &str) -> String {
    match quarb::Query::parse(q, &doc()) {
        Err(e) => e.to_string(),
        Ok(_) => panic!("{q} parsed"),
    }
}

#[test]
fn the_refusal_names_the_likelier_spelling_first() {
    let e = refused("/rows/* @| # @| melt(:k)[..3]");
    assert!(
        e.contains(
            "after '@|' 'melt' may answer several threads, and a bracket reads inside one \
             value: read inside each answer with '@| melt(:k) | $_[..3]', or select the \
             threads with '@| melt(:k) @| [..3]'"
        ),
        "{e}"
    );
    let e = refused("/rows/*::k @| sort[..3]");
    assert!(
        e.contains(
            "after '@|' 'sort' may answer several threads, and a bracket reads inside one \
             value: select the threads with '@| sort @| [..3]', or read inside each answer \
             with '@| sort | $_[..3]'"
        ),
        "{e}"
    );
    let e = refused("/rows/*::k @| top(2; ::)[..1]");
    assert!(
        e.contains(
            "after '@|' 'top' answers threads, and a bracket reads inside one value: select \
             the threads with '@| top(2; ::) @| [..1]', or read inside each answer with \
             '@| top(2; ::) | $_[..1]'"
        ),
        "{e}"
    );
}
