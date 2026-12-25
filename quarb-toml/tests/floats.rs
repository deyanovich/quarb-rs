//! `inf` and `nan` are floats (the user's ruling AS238 of
//! 2026-12-10), under either sign and wherever a document holds one:
//! the value CBOR's reader has for the same float, under the kind
//! `number`. They were null: the document was read into a JSON
//! value, which has no number for them.

use quarb::Value;
use quarb_json::{JsonAdapter, Reading};

const READINGS: [Reading; 2] = [Reading::Node, Reading::Property];

/// The answers of a query, each in its quarb form.
fn answers(adapter: &JsonAdapter, query: &str) -> Vec<String> {
    match quarb::run(query, adapter).unwrap_or_else(|e| panic!("{query}: {e}")) {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| adapter.pointer(n)).collect(),
    }
}

/// The six spellings TOML has.
const SPELLINGS: &str = "plain = inf
plus = +inf
minus = -inf
nan = nan
plus_nan = +nan
minus_nan = -nan
";

const SHELF: &str = "far = inf
minus = -inf
none = nan
near = 1.5
list = [inf, 2.0, -inf, nan]
shelf = [{ far = inf }, { title = \"Iliad\" }]
mixed = [inf, { far = nan }]
title = \"Iliad\"
word = \"inf\"
";

#[test]
fn every_spelling_is_the_float() {
    for reading in READINGS {
        let a = quarb_toml::parse_as(SPELLINGS, reading).unwrap();
        assert_eq!(
            answers(
                &a,
                "^ | @(::plain; ::plus; ::minus; ::nan; ::plus_nan; ::minus_nan)"
            ),
            ["@(inf; inf; -inf; nan; nan; nan)"],
            "{reading:?}"
        );
    }
    // each is a node of a number in the first reading (it was
    // `@("plain"; null; "null"; "null"; @("null"; "scalar"); null)`)
    let a = quarb_toml::parse(SPELLINGS).unwrap();
    assert_eq!(
        answers(&a, "/* | @(:name; ::; :kind; :::type; :traits; :::length)"),
        [
            r#"@("plain"; inf; "number"; "number"; @("number"; "scalar"); null)"#,
            r#"@("plus"; inf; "number"; "number"; @("number"; "scalar"); null)"#,
            r#"@("minus"; -inf; "number"; "number"; @("number"; "scalar"); null)"#,
            r#"@("nan"; nan; "number"; "number"; @("number"; "scalar"); null)"#,
            r#"@("plus_nan"; nan; "number"; "number"; @("number"; "scalar"); null)"#,
            r#"@("minus_nan"; nan; "number"; "number"; @("number"; "scalar"); null)"#,
        ]
    );
}

/// The float computes and compares as a float does, IEEE's way: the
/// value is the one CBOR's reader has for the same float. (Each
/// answer was null, or false, the null's.)
#[test]
fn the_floats_compute_and_compare() {
    for reading in READINGS {
        let a = quarb_toml::parse_as(SHELF, reading).unwrap();
        for (query, answer) in [
            ("^ | ::far | type", r#""float""#),
            ("^ | ::none | type", r#""float""#),
            ("^ | ::far + 1", "inf"),
            ("^ | ::far - ::far", "nan"),
            ("^ | ::minus * 2", "-inf"),
            ("^ | 1 / ::far", "0.0"),
            ("^ | ::none + 1", "nan"),
            ("^ | ::far > 1e308", "true"),
            ("^ | ::minus < ::far", "true"),
            ("^ | ::far = inf", "true"),
            ("^ | ::far = ::far", "true"),
            // NaN equals nothing, itself included
            ("^ | ::none = ::none", "false"),
            ("^ | ::none = nan", "false"),
            ("^ | ::none < ::far", "false"),
            ("^ | ::none > ::far", "false"),
            ("^ | ::list", "@(inf; 2.0; -inf; nan)"),
            ("^ | ::list | sort", "@(-inf; 2.0; inf; nan)"),
            ("^ | ::list | max", "inf"),
            ("^ | ::list | min", "-inf"),
            ("^ | ::list | sum", "nan"),
            // no null: the default is not taken
            ("^ | ::far ?? 0", "inf"),
            ("/shelf/1::far", "inf"),
            ("/mixed/2::far", "nan"),
            // a text that spells the word is a text
            ("^ | ::word | type", r#""text""#),
        ] {
            assert_eq!(answers(&a, query), [answer], "{reading:?}: {query}");
        }
    }
    // the nodes of the first reading
    let a = quarb_toml::parse(SHELF).unwrap();
    assert_eq!(
        answers(&a, "/*<number> | :name"),
        [r#""far""#, r#""minus""#, r#""none""#, r#""near""#]
    );
    assert_eq!(answers(&a, "/*<null> | :name"), Vec::<String>::new());
    assert_eq!(
        answers(&a, "/list/*:: @| sort"),
        ["-inf", "2.0", "inf", "nan"]
    );
    assert_eq!(answers(&a, "/list/*:: @| max"), ["inf"]);
    assert_eq!(answers(&a, "/mixed/1::"), ["inf"]);
    // the item of a list beside a table, in the second
    let a = quarb_toml::parse_as(SHELF, Reading::Property).unwrap();
    assert_eq!(answers(&a, "/mixed | ::"), ["@(inf)"]);
    assert_eq!(answers(&a, "/mixed::1"), ["inf"]);
}

/// JSON has no spelling for the three, so the JSON form writes null,
/// as it does for any such float (and as it did for the null).
#[test]
fn the_json_form_writes_null() {
    for reading in READINGS {
        let a = quarb_toml::parse_as(SPELLINGS, reading).unwrap();
        assert_eq!(
            answers(&a, "^ | json"),
            [
                r#""{\"plain\": null, \"plus\": null, \"minus\": null, \"nan\": null, \"plus_nan\": null, \"minus_nan\": null}""#
            ],
            "{reading:?}"
        );
        assert_eq!(answers(&a, "^ | ::plain | json"), [r#""null""#]);
    }
    let a = quarb_toml::parse(SPELLINGS).unwrap();
    assert_eq!(answers(&a, "/plain | json"), [r#""null""#]);
}

/// What TOML does not write as a float is refused as it was: the
/// words in another case, and a number past the largest float.
#[test]
fn what_toml_does_not_write_is_refused() {
    for text in ["x = Inf\n", "x = NaN\n", "x = Infinity\n", "x = 1e999\n"] {
        assert!(quarb_toml::parse(text).is_err(), "{text:?}");
    }
}

/// A text of the document beside such a float is that text, one that
/// begins with U+0000 too (the adapter's stand-in for a kept float
/// begins so).
#[test]
fn a_text_beside_a_float_is_that_text() {
    for reading in READINGS {
        let a = quarb_toml::parse_as(
            "far = inf\nodd = \"\\u00000\"\ntitle = \"Iliad\"\n",
            reading,
        )
        .unwrap();
        let read = match quarb::run("^ | @(::far; ::odd; ::title)", &a).unwrap() {
            quarb::QueryResult::Values(vs) => vs,
            quarb::QueryResult::Nodes(_) => panic!("nodes"),
        };
        let [Value::List(items)] = read.as_slice() else {
            panic!("{reading:?}: {read:?}");
        };
        assert_eq!(items[0], Value::Float(f64::INFINITY));
        assert_eq!(items[1], Value::Str("\u{0}0".into()));
        assert_eq!(items[2], Value::Str("Iliad".into()));
    }
}
