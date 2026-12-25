//! `.inf` and `.nan` are floats (the user's ruling AS238 of
//! 2026-12-10), in every spelling YAML has for them and wherever a
//! document holds one: the value CBOR's reader has for the same
//! float, under the kind `number`. They were null: the reader hands
//! the adapter a JSON value, which has no number for them.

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

/// The spellings of the core schema: an infinity in three cases,
/// bare or under either sign, and NaN in three cases.
const SPELLINGS: &str = "plain: .inf
title: .Inf
upper: .INF
plus: +.inf
plus_title: +.Inf
plus_upper: +.INF
minus: -.inf
minus_title: -.Inf
minus_upper: -.INF
nan: .nan
nan_title: .NaN
nan_upper: .NAN
";

const SHELF: &str = "far: .inf
minus: -.inf
none: .nan
near: 1.5
list: [.inf, 2, -.inf, .nan]
shelf:
  - far: .inf
  - .nan
  - title: Iliad
nothing: ~
title: Iliad
";

#[test]
fn every_spelling_is_the_float() {
    for reading in READINGS {
        let a = quarb_yaml::parse_as(SPELLINGS, reading).unwrap();
        assert_eq!(
            answers(
                &a,
                "^ | @(::plain; ::title; ::upper; ::plus; ::plus_title; ::plus_upper; \
                 ::minus; ::minus_title; ::minus_upper; ::nan; ::nan_title; ::nan_upper)"
            ),
            ["@(inf; inf; inf; inf; inf; inf; -inf; -inf; -inf; nan; nan; nan)"],
            "{reading:?}"
        );
    }
    // each is a node of a number in the first reading (it was
    // `@("plain"; null; "null"; "null"; @("null"; "scalar"); null)`)
    let a = quarb_yaml::parse(SPELLINGS).unwrap();
    assert_eq!(
        answers(&a, "/* | @(:name; ::; :kind; :::type; :traits; :::length)"),
        [
            r#"@("plain"; inf; "number"; "number"; @("number"; "scalar"); null)"#,
            r#"@("title"; inf; "number"; "number"; @("number"; "scalar"); null)"#,
            r#"@("upper"; inf; "number"; "number"; @("number"; "scalar"); null)"#,
            r#"@("plus"; inf; "number"; "number"; @("number"; "scalar"); null)"#,
            r#"@("plus_title"; inf; "number"; "number"; @("number"; "scalar"); null)"#,
            r#"@("plus_upper"; inf; "number"; "number"; @("number"; "scalar"); null)"#,
            r#"@("minus"; -inf; "number"; "number"; @("number"; "scalar"); null)"#,
            r#"@("minus_title"; -inf; "number"; "number"; @("number"; "scalar"); null)"#,
            r#"@("minus_upper"; -inf; "number"; "number"; @("number"; "scalar"); null)"#,
            r#"@("nan"; nan; "number"; "number"; @("number"; "scalar"); null)"#,
            r#"@("nan_title"; nan; "number"; "number"; @("number"; "scalar"); null)"#,
            r#"@("nan_upper"; nan; "number"; "number"; @("number"; "scalar"); null)"#,
        ]
    );
}

/// What YAML has as a text is a text still: NaN under a sign, another
/// mix of cases, the bare words, a quoted spelling.
#[test]
fn what_yaml_reads_as_a_text_is_a_text() {
    let texts = "a: +.nan\nb: -.nan\nc: .Nan\nd: .iNf\ne: inf\nf: nan\ng: \".inf\"\n\
                 h: '.nan'\ni: .infinity\nj: -inf\nk: NaN\nl: Infinity\n";
    for reading in READINGS {
        let a = quarb_yaml::parse_as(texts, reading).unwrap();
        assert_eq!(
            answers(&a, "^ | %"),
            [
                r#"%(a = "+.nan"; b = "-.nan"; c = ".Nan"; d = ".iNf"; e = "inf"; f = "nan"; g = ".inf"; h = ".nan"; i = ".infinity"; j = "-inf"; k = "NaN"; l = "Infinity")"#
            ],
            "{reading:?}"
        );
    }
}

/// The float computes and compares as a float does, IEEE's way: the
/// value is the one CBOR's reader has for the same float. (Each
/// answer was null, or false, the null's.)
#[test]
fn the_floats_compute_and_compare() {
    for reading in READINGS {
        let a = quarb_yaml::parse_as(SHELF, reading).unwrap();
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
            ("^ | ::list", "@(inf; 2; -inf; nan)"),
            ("^ | ::list | sort", "@(-inf; 2; inf; nan)"),
            ("^ | ::list | max", "inf"),
            ("^ | ::list | min", "-inf"),
            ("^ | ::list | sum", "nan"),
            // no null: the default is not taken
            ("^ | ::far ?? 0", "inf"),
            ("^ | ::nothing ?? 0", "0"),
            ("/shelf/1::far", "inf"),
        ] {
            assert_eq!(answers(&a, query), [answer], "{reading:?}: {query}");
        }
    }
    // the nodes of the first reading
    let a = quarb_yaml::parse(SHELF).unwrap();
    assert_eq!(answers(&a, "/*[:: > 1e308] | :name"), [r#""far""#]);
    assert_eq!(
        answers(&a, "/*<number> | :name"),
        [r#""far""#, r#""minus""#, r#""none""#, r#""near""#]
    );
    assert_eq!(answers(&a, "/*<null> | :name"), [r#""nothing""#]);
    assert_eq!(
        answers(&a, "/list/* | :::type"),
        [r#""number""#, r#""number""#, r#""number""#, r#""number""#]
    );
    assert_eq!(
        answers(&a, "/list/*:: @| sort"),
        ["-inf", "2", "inf", "nan"]
    );
    assert_eq!(answers(&a, "/list/*:: @| max"), ["inf"]);
    assert_eq!(answers(&a, "/shelf/2::"), ["nan"]);
    // the items of a list beside a container, in the second
    let a = quarb_yaml::parse_as(SHELF, Reading::Property).unwrap();
    assert_eq!(answers(&a, "/shelf | ::"), ["@(nan)"]);
    assert_eq!(answers(&a, "/shelf::2"), ["nan"]);
}

/// In each document of a stream, as a document of its own, and in a
/// list at the root.
#[test]
fn in_a_stream_a_scalar_document_and_a_list_at_the_root() {
    for reading in READINGS {
        let a = quarb_yaml::parse_as("a: .inf\n---\nb: .nan\n---\n-.inf\n", reading).unwrap();
        assert_eq!(answers(&a, "/1 | ::a"), ["inf"], "{reading:?}");
        assert_eq!(answers(&a, "/2 | ::b"), ["nan"], "{reading:?}");
        let a = quarb_yaml::parse_as(".inf\n", reading).unwrap();
        assert_eq!(
            answers(&a, "^ | @(::; :kind; :::type; :traits)"),
            [r#"@(inf; "number"; "number"; @("number"; "scalar"))"#],
            "{reading:?}"
        );
    }
    let a = quarb_yaml::parse("a: .inf\n---\nb: .nan\n---\n-.inf\n").unwrap();
    assert_eq!(answers(&a, "/3 | ::"), ["-inf"]);
    let a = quarb_yaml::parse("[.inf, 1, .nan]\n").unwrap();
    assert_eq!(answers(&a, "/* | ::"), ["inf", "1", "nan"]);
    let a = quarb_yaml::parse_as("[.inf, 1, .nan]\n", Reading::Property).unwrap();
    assert_eq!(answers(&a, "^ | ::"), ["@(inf; 1; nan)"]);
}

/// Under the tag `!!float`, which reads a quoted scalar with its
/// escapes undone (the text spells no `.inf`); through an alias;
/// under a merge key; and under a tag of the file's own.
#[test]
fn under_a_tag_through_an_alias_and_under_a_merge() {
    let text = "a: !!float \"\\x2einf\"\nb: &far .inf\nc: *far\nbase: &b {x: .nan}\n\
                m:\n  <<: *b\n  y: !scroll .inf\n";
    for reading in READINGS {
        let a = quarb_yaml::parse_as(text, reading).unwrap();
        assert_eq!(
            answers(&a, "^ | @(::a; ::b; ::c)"),
            ["@(inf; inf; inf)"],
            "{reading:?}"
        );
        assert_eq!(answers(&a, "/m | @(::x; ::y)"), ["@(nan; inf)"]);
        assert_eq!(answers(&a, "/base | ::x"), ["nan"]);
        // the tagged one alone, in a text that spells no such float
        let a = quarb_yaml::parse_as("a: !!float \"\\x2einf\"\n", reading).unwrap();
        assert_eq!(answers(&a, "^ | ::a"), ["inf"], "{reading:?}");
    }
}

/// JSON has no spelling for the three, so the JSON form writes null,
/// as it does for any such float (and as it did for the null).
#[test]
fn the_json_form_writes_null() {
    for reading in READINGS {
        let a = quarb_yaml::parse_as(SPELLINGS, reading).unwrap();
        assert_eq!(
            answers(&a, "^ | json"),
            [
                r#""{\"plain\": null, \"title\": null, \"upper\": null, \"plus\": null, \"plus_title\": null, \"plus_upper\": null, \"minus\": null, \"minus_title\": null, \"minus_upper\": null, \"nan\": null, \"nan_title\": null, \"nan_upper\": null}""#
            ],
            "{reading:?}"
        );
        assert_eq!(answers(&a, "^ | ::plain | json"), [r#""null""#]);
    }
    let a = quarb_yaml::parse(SPELLINGS).unwrap();
    assert_eq!(answers(&a, "/plain | json"), [r#""null""#]);
}

/// A text of the document beside such a float is that text, one that
/// begins with U+0000 too (the adapter's stand-in for a kept float
/// begins so).
#[test]
fn a_text_beside_a_float_is_that_text() {
    for reading in READINGS {
        let a = quarb_yaml::parse_as("far: .inf\nodd: \"\\00\"\ntitle: Iliad\n", reading).unwrap();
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

/// A file that is refused is refused in the reader's words, whether
/// it holds such a float or not.
#[test]
fn a_refusal_is_the_readers() {
    let refused = |text: &str| match quarb_yaml::parse(text) {
        Ok(_) => "read".to_string(),
        Err(e) => e.to_string(),
    };
    for (with, without) in [
        ("a: .inf\na: 2\n", "a: 1\na: 2\n"),
        ("x: .inf\nb: [1\n", "x: 1\nb: [1\n"),
        ("x: .inf\n---\nb: [1, 2\n", "x: 1\n---\nb: [1, 2\n"),
        ("x: .inf\n---\nb: 1\nb: 2\n", "x: 1\n---\nb: 1\nb: 2\n"),
    ] {
        assert_ne!(refused(with), "read", "{with:?}");
        assert_eq!(refused(with), refused(without), "{with:?}");
    }
}
