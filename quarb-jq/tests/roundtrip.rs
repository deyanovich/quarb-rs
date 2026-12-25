//! End-to-end tests: jq filters translated by the importer and
//! executed through the engine against a parsed JSON document.

use quarb_json::JsonAdapter;

const DOC: &str = r#"{
  "users": [
    {"name": "Ada", "age": 36, "email": "ada@example.org", "tags": ["admin", "dev"]},
    {"name": "Bo", "age": 17, "tags": ["dev"]},
    {"name": "Cy", "age": 64, "email": "cy@example.org", "tags": []}
  ],
  "nums": [3, 1, 4, 1, 5],
  "site": {"title": "quarb", "active": true}
}"#;

fn values(jq: &str) -> Vec<String> {
    let query = quarb_jq::translate(jq).unwrap().query;
    let adapter = JsonAdapter::parse(DOC).unwrap();
    match quarb::run(&query, &adapter).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(_) => panic!("expected values for {query}"),
    }
}

fn nodes(jq: &str) -> Vec<String> {
    let query = quarb_jq::translate_nodes(jq).unwrap().query;
    let adapter = JsonAdapter::parse(DOC).unwrap();
    match quarb::run(&query, &adapter).unwrap() {
        quarb::QueryResult::Nodes(ns) => ns.into_iter().map(|n| adapter.pointer(n)).collect(),
        quarb::QueryResult::Values(_) => panic!("expected nodes for {query}"),
    }
}

#[test]
fn navigation() {
    assert_eq!(values(".users[0].name"), vec!["Ada"]);
    assert_eq!(values(".users[].name"), vec!["Ada", "Bo", "Cy"]);
    assert_eq!(values(".users[-1].name"), vec!["Cy"]);
    assert_eq!(values(".site.title"), vec!["quarb"]);
    assert_eq!(values(".users[0].tags[1]"), vec!["dev"]);
    assert_eq!(nodes(".users[1]"), vec!["/users/2"]);
    assert_eq!(nodes(".users[0:2]"), vec!["/users/1", "/users/2"]);
    assert_eq!(nodes(".users[-2:]"), vec!["/users/2", "/users/3"]);
}

#[test]
fn select_filters() {
    assert_eq!(
        values(".users[] | select(.age > 30) | .name"),
        vec!["Ada", "Cy"]
    );
    assert_eq!(
        values(r#".users[] | select(.name == "Bo") | .age"#),
        vec!["17"]
    );
    assert_eq!(
        values(".users[] | select(.age >= 18 and .age < 40) | .name"),
        vec!["Ada"]
    );
    assert_eq!(
        values(r#".users[] | select(has("email")) | .name"#),
        vec!["Ada", "Cy"]
    );
    assert_eq!(nodes(".users[] | select(.age < 18)"), vec!["/users/2"]);
}

#[test]
fn functions() {
    assert_eq!(values(".users | length"), vec!["3"]);
    assert_eq!(values(".users[0].tags | length"), vec!["2"]);
    assert_eq!(values(".nums | add"), vec!["14"]);
    assert_eq!(values(".nums | min"), vec!["1"]);
    assert_eq!(values(".nums | max"), vec!["5"]);
    // (an array that is the whole answer is one list)
    assert_eq!(values(".nums | unique"), vec!["1, 3, 4, 5"]);
    assert_eq!(values(".nums | sort | first"), vec!["1"]);
    assert_eq!(values(r#".users[0].tags | join(", ")"#), vec!["admin, dev"]);
    // (`keys` is refused in strict mode: of an array jq answers the
    // indices from zero; an object's keys agree)
    assert!(quarb_jq::translate(".site | keys").is_err());
    let lenient = quarb_jq::translate_lenient(".site | keys").unwrap().query;
    let adapter = JsonAdapter::parse(DOC).unwrap();
    match quarb::run(&lenient, &adapter).unwrap() {
        quarb::QueryResult::Values(vs) => assert_eq!(
            vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
            ["active, title"]
        ),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    }
    assert_eq!(values(".users | map(.age)"), vec!["36, 17, 64"]);
    assert_eq!(values(".users | map(.age) | add"), vec!["117"]);
    assert_eq!(values("[.users[].age] | length"), vec!["3"]);
    assert_eq!(values("[.users[] | select(.age > 30)] | length"), vec!["2"]);
}

#[test]
fn slice_composition() {
    // a slice streams elements, so consuming commands must not
    // re-iterate
    assert_eq!(values(".users[0:2] | map(.name)"), vec!["Ada, Bo"]);
    assert_eq!(values(".users[1:] | length"), vec!["2"]);
    assert_eq!(values(".nums[2:4] | add"), vec!["5"]);
    assert_eq!(values(".users[1:][] | .name"), vec!["Bo", "Cy"]);
    // `[]` right after the slice opens it as the pipe form does: jq
    // answers the items one by one, no array (the slice's box stayed
    // on this form for one pin and answered one list)
    assert_eq!(values(".users[1:][].name"), vec!["Bo", "Cy"]);
    assert_eq!(values(".users[0:2][].name"), vec!["Ada", "Bo"]);
    assert_eq!(values(".nums[2:4][]"), vec!["4", "1"]);
}

/// `--lenient`: the by-key functions run on the engine. Where no
/// key is null and no key ties, the answers are jq's own (checked
/// against jq 1.8 for the same filters over this document); the
/// two places they differ are the ones the warnings name.
#[test]
fn lenient_by_key_functions_answer() {
    const EVENTS: &str = r#"{"events": [
      {"id": 46817, "kind": "read",  "payload": {"duration_ms": 12}},
      {"id": 46818, "kind": "write", "payload": {"duration_ms": 340}},
      {"id": 46819, "kind": "read",  "payload": {"duration_ms": 75}},
      {"id": 46820, "kind": "write", "payload": {}},
      {"id": 46821, "kind": "read",  "payload": {"duration_ms": 75}}
    ]}"#;
    let run = |jq: &str| -> Vec<String> {
        let query = quarb_jq::translate_lenient(jq).unwrap().query;
        let adapter = JsonAdapter::parse(EVENTS).unwrap();
        match quarb::run(&query, &adapter).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
            quarb::QueryResult::Nodes(_) => panic!("expected values for {query}"),
        }
    };
    // as jq answers them
    assert_eq!(
        run(".events | sort_by(.id) | map(.id)"),
        ["46817, 46818, 46819, 46820, 46821"]
    );
    assert_eq!(run(".events | sort_by(.kind, .id) | .[0].id"), ["46817"]);
    assert_eq!(run(".events | sort_by(.id) | .[-1].kind"), ["read"]);
    assert_eq!(
        run(".events | sort_by(.id) | .[1:3] | .[].id"),
        ["46818", "46819"]
    );
    assert_eq!(run(".events | sort_by(.id) | length"), ["5"]);
    assert_eq!(
        run(".events | max_by(.payload.duration_ms) | .id"),
        ["46818"]
    );
    assert_eq!(
        run(".events | unique_by(.kind) | map(.id)"),
        ["46817, 46818"]
    );
    assert_eq!(run(".events | group_by(.kind) | map(length)"), ["3, 2"]);
    assert_eq!(run(".events[1:4] | min_by(.id) | .kind"), ["write"]);
    // the null key (46820 has no duration): jq sorts it first and
    // answers it as the least; here it sorts last and does not
    // compete
    assert_eq!(
        run(".events | sort_by(.payload.duration_ms) | map(.id)"),
        ["46817, 46819, 46821, 46818, 46820"]
    );
    assert_eq!(
        run(".events | min_by(.payload.duration_ms) | .id"),
        ["46817"]
    );
    // a tie: every element of the extreme key answers (jq: one)
    assert_eq!(
        run(".events[2:5] | max_by(.payload.duration_ms) | .id"),
        ["46819", "46821"]
    );
}

/// The review of 2026-11-23, the jq importer. `or` is `||` (the
/// bare word is retired, and every translation of a jq `or` was
/// refused by the parser); a `select` on the root stands on the root
/// anchor; a text and a name are written so that Quarb reads the
/// same text back, a backslash and a quote included.
#[test]
fn the_importer_writes_what_quarb_reads() {
    assert_eq!(
        values(r#".users[] | select(.name == "Ada" or .age > 60) | .name"#),
        vec!["Ada", "Cy"]
    );
    assert_eq!(
        quarb_jq::translate(r#". | select(.t == "x") | .w"#)
            .unwrap()
            .query,
        r#"^ @| [/t:: = "x"] | (/w::)"#
    );
    assert_eq!(
        values(r#". | select(.site.title == "quarb") | .site.title"#),
        vec!["quarb"]
    );
    let translated = |jq: &str| quarb_jq::translate(jq).unwrap().query;
    // a text with nothing to escape stands as it did
    assert_eq!(
        translated(r#".users[] | select(.name == "Ada")"#),
        r#"/users/*[/name:: = "Ada"]::"#
    );
    // a backslash is escaped: jq's "a\\\\n" is the text a\\n
    assert_eq!(
        translated(r#".users[] | select(.name == "a\\\\n")"#),
        r#"/users/*[/name:: = "a\\\\n"]::"#
    );
    // both quotes: escaped as the engine prints a string
    assert_eq!(
        translated(r#".users[] | select(.name == "say \"hi\" it's")"#),
        r#"/users/*[/name:: = "say \"hi\" it's"]::"#
    );
    // a name that holds a quote
    assert_eq!(translated(r#"."it's".v"#), r#"/"it's"/v::"#);
    // and each of them is a query the parser takes
    for jq in [
        r#".users[] | select(.name == "a\\\\n")"#,
        r#".users[] | select(.name == "say \"hi\" it's")"#,
        r#"."it's".v"#,
    ] {
        let adapter = JsonAdapter::parse(DOC).unwrap();
        quarb::run(&translated(jq), &adapter).unwrap_or_else(|e| panic!("{jq}: {e}"));
    }
}

/// An array function after a path that iterated reduces each
/// element's array, as jq does (the review of 2026-11-23): the
/// context's reducer joined them all into one answer. A function
/// that answers an array has no per-thread form and is refused
/// there; on one array the translation is as it was.
#[test]
fn an_array_function_after_an_iterated_path_is_per_element() {
    assert_eq!(
        values(r#".users[] | .tags | join(",")"#),
        vec!["admin,dev", "dev", ""]
    );
    // the third user's array is empty: its first is a null, which
    // this printer writes as the empty text
    assert_eq!(values(".users[].tags | first"), vec!["admin", "dev", ""]);
    let refused = |jq: &str| quarb_jq::translate(jq).unwrap_err().to_string();
    assert!(refused(".users[] | .tags | sort").contains("sort of each array of an iterated path"),);
    assert!(refused(".users[] | .tags | keys").contains("keys of each node of an iterated path"),);
    // one array: as before
    assert_eq!(
        quarb_jq::translate(".nums | add").unwrap().query,
        "/nums/*:: @| @ | (\"text\" <<= ($_ $| type) ? ($_ | join(\"\")) : ($_ | sum))"
    );
    assert_eq!(values(".nums | add"), vec!["14"]);
}

/// Valid jq the translator has no form for is refused by the code
/// of the reason, as every construct with no translation is (the
/// review of 2026-11-23): it was told as a mistake in the filter,
/// "jq syntax error at offset 7: unexpected '*'". A character that
/// is no jq is a syntax error still.
#[test]
fn jq_with_no_translation_is_not_a_syntax_error() {
    for (jq, reason) in [
        (".price * 2", "arithmetic (the '*' operator)"),
        (".books[] | .price + 1", "arithmetic (the '+' operator)"),
        (".a - 1", "arithmetic (the '-' operator)"),
        (".a // 0", "the alternative operator '//'"),
        (
            ".title, .author",
            "the comma operator (several outputs of one input)",
        ),
        (
            r#"select(.title | test("^I"))"#,
            "a pipe inside select's condition",
        ),
    ] {
        let e = quarb_jq::translate(jq).unwrap_err();
        assert_eq!(
            e.not_translated(),
            Some((quarb::diagnostic::CONSTRUCT_NOT_TRANSLATED, reason, false)),
            "{jq}: {e}"
        );
    }
    assert!(matches!(
        quarb_jq::translate(".a ~ 1"),
        Err(quarb_jq::JqError::Syntax(..))
    ));
}

/// More valid jq with no translation, told by its name (the review
/// of 2026-12-17, bridges-sql B-M1). Each was a syntax error, three
/// of them "at offset 0": a filter in parentheses, a literal as a
/// filter, a comparison outside `select`, a function of two
/// arguments. A place where no jq stands is a syntax error still,
/// and names where it stands.
#[test]
fn more_jq_with_no_translation_is_told_by_its_name() {
    use quarb::diagnostic::{CONSTRUCT_NOT_TRANSLATED, FUNCTION_NOT_TRANSLATED};
    for (jq, code, reason) in [
        (
            ".books[] | (.tags | length)",
            CONSTRUCT_NOT_TRANSLATED,
            "a filter in parentheses where a step or a function is read",
        ),
        (
            r#".a | "x""#,
            CONSTRUCT_NOT_TRANSLATED,
            "a literal as a filter (it answers the literal once for each input)",
        ),
        (
            ".books | length > 3",
            CONSTRUCT_NOT_TRANSLATED,
            "a comparison outside select (the '>' operator: it answers true or false for each \
             input)",
        ),
        (
            r#"select(any(.tags[]; . == "verse"))"#,
            FUNCTION_NOT_TRANSLATED,
            "a function of more than one argument (the ';' between them)",
        ),
    ] {
        let e = quarb_jq::translate(jq).unwrap_err();
        assert_eq!(e.not_translated(), Some((code, reason, false)), "{jq}: {e}");
    }
    let e = quarb_jq::translate(".a | )").unwrap_err();
    assert!(
        matches!(e, quarb_jq::JqError::Syntax(5, _)),
        "the offset of what stands there: {e}"
    );
}
