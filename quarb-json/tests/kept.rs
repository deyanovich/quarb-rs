//! What the JSON value cannot write reaches the adapter: a float
//! that is no finite number and an instant, each kept by a reader
//! beside the JSON value it hands over ([`quarb_json::Kept`]) and
//! put back where its stand-in stood ([`JsonAdapter::restore`]).
//! The YAML and the TOML readers come this way (the user's rulings
//! AS238 and AS239 of 2026-12-10). A JSON file does not, and reads
//! as it did.

use quarb::Value;
use quarb_json::{JsonAdapter, Kept, Reading};
use serde_json::{Value as Json, json};

/// The answers of a query, each in its quarb form.
fn answers(adapter: &JsonAdapter, query: &str) -> Vec<String> {
    match quarb::run(query, adapter).unwrap_or_else(|e| panic!("{query}: {e}")) {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| adapter.pointer(n)).collect(),
    }
}

/// The values a query answers.
fn values(adapter: &JsonAdapter, query: &str) -> Vec<Value> {
    match quarb::run(query, adapter).unwrap_or_else(|e| panic!("{query}: {e}")) {
        quarb::QueryResult::Values(vs) => vs,
        quarb::QueryResult::Nodes(_) => panic!("{query}: nodes"),
    }
}

/// A document as a reader hands it over, with a scalar of each kind
/// kept: under a key, in a list of scalars, in a list beside a
/// container and in a list within a list, plain scalars among them.
fn document(kept: &mut Kept) -> Json {
    json!({
        "far": kept.float(f64::INFINITY),
        "near": kept.float(1.5),
        "none": kept.float(f64::NAN),
        "when": kept.instant("1979-05-27T00:32:00-07:00").unwrap(),
        "title": kept.text("Iliad".into()),
        "list": [
            kept.float(f64::NEG_INFINITY),
            2,
            kept.instant("1979-05-27T07:32:00Z").unwrap()
        ],
        "shelf": [{"far": kept.float(f64::INFINITY)}, kept.float(f64::NAN)],
        "nested": [[kept.float(f64::INFINITY), 1]],
    })
}

/// The first reading: a kept scalar is the value of its node. A float
/// that is no finite number is a number, as a finite one is and as
/// CBOR's is. An instant is its node's value, and the node keeps the
/// kind of a text: the adapter's kinds have no word for an instant.
#[test]
fn a_kept_scalar_is_its_nodes_value_in_the_first_reading() {
    let mut kept = Kept::new();
    let value = document(&mut kept);
    let a = JsonAdapter::from_json_value_as(value, Reading::Node).restore(kept);
    assert_eq!(
        answers(
            &a,
            "/*<scalar> | @(:name; ::; :kind; :::type; :traits; :::length)"
        ),
        [
            r#"@("far"; inf; "number"; "number"; @("number"; "scalar"); null)"#,
            r#"@("near"; 1.5; "number"; "number"; @("number"; "scalar"); null)"#,
            r#"@("none"; nan; "number"; "number"; @("number"; "scalar"); null)"#,
            r#"@("when"; 1979-05-27T00:32:00-07:00; "instant"; "instant"; @("instant"; "scalar"); null)"#,
            r#"@("title"; "Iliad"; "string"; "string"; @("string"; "scalar"); 5)"#,
        ]
    );
    // a scalar under a key is its container's property as well, and a
    // list of scalars one property
    assert_eq!(
        answers(&a, "^ | @(::far; ::near; ::none; ::when; ::title; ::list)"),
        [
            r#"@(inf; 1.5; nan; 1979-05-27T00:32:00-07:00; "Iliad"; @(-inf; 2; 1979-05-27T07:32:00Z))"#
        ]
    );
    assert_eq!(
        answers(&a, "/list/* | @(::; :::type)"),
        [
            r#"@(-inf; "number")"#,
            r#"@(2; "number")"#,
            r#"@(1979-05-27T07:32:00Z; "instant")"#,
        ]
    );
    assert_eq!(answers(&a, "/shelf/1/far::"), ["inf"]);
    assert_eq!(answers(&a, "/shelf/2::"), ["nan"]);
    assert_eq!(answers(&a, "/nested/1/1::"), ["inf"]);
}

/// The second reading: a kept scalar is a property of its container,
/// an item of a list of scalars, or an item of a list node, and no
/// node.
#[test]
fn a_kept_scalar_is_a_property_in_the_second_reading() {
    let mut kept = Kept::new();
    let value = document(&mut kept);
    let a = JsonAdapter::from_json_value_as(value, Reading::Property).restore(kept);
    assert_eq!(
        answers(&a, "^ | @(::far; ::near; ::none; ::when; ::title; ::list)"),
        [
            r#"@(inf; 1.5; nan; 1979-05-27T00:32:00-07:00; "Iliad"; @(-inf; 2; 1979-05-27T07:32:00Z))"#
        ]
    );
    assert_eq!(answers(&a, "//far @| count"), ["0"]);
    assert_eq!(answers(&a, "/shelf/1::far"), ["inf"]);
    assert_eq!(answers(&a, "/shelf | ::"), ["@(nan)"]);
    assert_eq!(answers(&a, "/shelf::2"), ["nan"]);
    assert_eq!(answers(&a, "/nested/1 | ::"), ["@(inf; 1)"]);
    assert_eq!(answers(&a, "/nested/1::1"), ["inf"]);
}

/// A kept scalar is the value it was: it has the type, and computes
/// and compares, in both readings.
#[test]
fn a_kept_scalar_is_typed() {
    for reading in [Reading::Node, Reading::Property] {
        let mut kept = Kept::new();
        let value = document(&mut kept);
        let a = JsonAdapter::from_json_value_as(value, reading).restore(kept);
        assert_eq!(
            answers(
                &a,
                "^ | @(::far | type; ::near | type; ::when | type; ::title | type)"
            ),
            [r#"@("float"; "float"; "instant"; "text")"#]
        );
        assert_eq!(answers(&a, "^ | ::far > 1e308"), ["true"]);
        assert_eq!(
            answers(&a, "^ | ::when + 1_d"),
            ["1979-05-28T00:32:00-07:00"]
        );
        assert_eq!(answers(&a, "^ | ::when > 1979-01-01"), ["true"]);
    }
}

/// A document that is one scalar, and one that is a list of scalars.
#[test]
fn a_scalar_document_and_a_list_of_scalars() {
    for reading in [Reading::Node, Reading::Property] {
        let mut kept = Kept::new();
        let value = kept.float(f64::INFINITY);
        let a = JsonAdapter::from_json_value_as(value, reading).restore(kept);
        assert_eq!(
            answers(&a, "^ | @(::; :kind; :::type; :traits)"),
            [r#"@(inf; "number"; "number"; @("number"; "scalar"))"#]
        );
        let mut kept = Kept::new();
        let value = kept.instant("1979-05-27T07:32:00Z").unwrap();
        let a = JsonAdapter::from_json_value_as(value, reading).restore(kept);
        assert_eq!(
            answers(&a, "^ | @(::; :kind; :::type; :traits)"),
            [r#"@(1979-05-27T07:32:00Z; "instant"; "instant"; @("instant"; "scalar"))"#]
        );
    }
    let list = |kept: &mut Kept| json!([kept.float(f64::NAN), 1]);
    let mut kept = Kept::new();
    let value = list(&mut kept);
    let a = JsonAdapter::from_json_value_as(value, Reading::Node).restore(kept);
    assert_eq!(
        answers(&a, "/* | @(::; :::type)"),
        [r#"@(nan; "number")"#, r#"@(1; "number")"#]
    );
    let mut kept = Kept::new();
    let value = list(&mut kept);
    let a = JsonAdapter::from_json_value_as(value, Reading::Property).restore(kept);
    assert_eq!(answers(&a, "^ | ::"), ["@(nan; 1)"]);
}

/// No text of a document is taken for a stand-in. One that begins as
/// a stand-in does, U+0000 and a place, is kept by the reader and
/// comes back as that text, beside a scalar that is kept at the
/// place it names; and where nothing is kept no text is looked at.
#[test]
fn a_text_is_not_taken_for_a_stand_in() {
    let like = "\u{0}0";
    for reading in [Reading::Node, Reading::Property] {
        let mut kept = Kept::new();
        let value = json!({
            "far": kept.float(f64::INFINITY),
            "odd": kept.text(like.into()),
            "list": [kept.text(like.into()), kept.float(f64::NAN)],
        });
        let a = JsonAdapter::from_json_value_as(value, reading).restore(kept);
        assert_eq!(
            values(&a, "^ | ::odd"),
            [Value::Str(like.into())],
            "{reading:?}"
        );
        assert_eq!(answers(&a, "^ | ::odd | type"), [r#""text""#]);
        let list = values(&a, "^ | ::list");
        let [Value::List(items)] = list.as_slice() else {
            panic!("{reading:?}: {list:?}");
        };
        assert_eq!(items[0], Value::Str(like.into()));
        assert!(matches!(items[1], Value::Float(f) if f.is_nan()));
        // nothing kept: a value handed over as it is
        let plain = JsonAdapter::from_json_value_as(json!({"odd": like}), reading);
        assert_eq!(values(&plain, "^ | ::odd"), [Value::Str(like.into())]);
        let plain = plain.restore(Kept::new());
        assert_eq!(values(&plain, "^ | ::odd"), [Value::Str(like.into())]);
    }
}

/// An instant is a date and a time with an offset. A text with no
/// offset, a date alone and a time alone are no point of the
/// timeline, and are not kept as one.
#[test]
fn an_instant_is_written_with_its_offset() {
    let mut kept = Kept::new();
    let read: Vec<bool> = [
        "1979-05-27T07:32:00Z",
        "1979-05-27 07:32:00+01:00",
        "1979-05-27T07:32:00",
        "1979-05-27",
        "07:32:00",
        "Iliad",
    ]
    .iter()
    .map(|text| kept.instant(text).is_some())
    .collect();
    assert_eq!(read, [true, true, false, false, false, false]);
}

/// A JSON file reads as it did: its reader keeps nothing. A text that
/// reads as an instant is a text, one that begins with U+0000 is
/// that text, a null is a null, and JSON has no spelling for an
/// infinity or for NaN.
#[test]
fn a_json_file_reads_as_it_did() {
    let text = r#"{"when": "1979-05-27T07:32:00Z", "odd": "\u00000", "far": null,
                   "big": 1e308, "list": [1, null]}"#;
    let node = JsonAdapter::parse(text).unwrap();
    assert_eq!(
        answers(
            &node,
            "/*<scalar> | @(:name; ::; :kind; :::type; :traits; :::length)"
        ),
        [
            r#"@("when"; "1979-05-27T07:32:00Z"; "string"; "string"; @("string"; "scalar"); 20)"#
                .to_string(),
            format!(
                "@(\"odd\"; \"{}\"; \"string\"; \"string\"; @(\"string\"; \"scalar\"); 2)",
                "\u{0}0"
            ),
            r#"@("far"; null; "null"; "null"; @("null"; "scalar"); null)"#.to_string(),
            r#"@("big"; 1e+308; "number"; "number"; @("number"; "scalar"); null)"#.to_string(),
        ]
    );
    for reading in [Reading::Node, Reading::Property] {
        let a = JsonAdapter::parse_as(text, reading).unwrap();
        assert_eq!(
            answers(&a, "^ | @(::when | type; ::far | type; ::list)"),
            [r#"@("text"; "null"; @(1; null))"#]
        );
        assert_eq!(values(&a, "^ | ::odd"), [Value::Str("\u{0}0".into())]);
        assert_eq!(
            answers(&a, "^ | json"),
            [
                r#""{\"when\": \"1979-05-27T07:32:00Z\", \"odd\": \"\\u00000\", \"far\": null, \"big\": 1e+308, \"list\": [1, null]}""#
            ]
        );
        for no_json in [
            r#"{"far": inf}"#,
            r#"{"far": Infinity}"#,
            r#"{"far": NaN}"#,
            r#"{"far": .inf}"#,
            r#"{"far": 1e999}"#,
        ] {
            assert!(
                JsonAdapter::parse_as(no_json, reading).is_err(),
                "{no_json}"
            );
        }
    }
}
