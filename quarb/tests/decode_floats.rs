//! `decode(yaml)` and `decode(toml)` read a float that is no finite
//! number as that float: `.inf` and `.nan` in YAML and `inf` and
//! `nan` in TOML are floats, as CBOR reads them (the user's ruling
//! AS238 of 2026-12-10, which names the notations and so every
//! reading of them: the docs session's reading of it). A mount of
//! the same text has them so; under `decode` they were null, the
//! text being read into a JSON value, which has no number for them.
//!
//! What stays a text at the mount stays a text here. So of a date
//! and a time since 0.80 (the user's ruling of 2026-12-23, L98):
//! `decode(toml)` reads them as the mount does, an instant where an
//! offset is written and the text where none is.
//!
//! Every answer here was taken from the engine's output.

use quarb::{ArborAdapter, NodeId, QueryResult};

/// A source of no nodes: every query here is a calculation.
struct Bare;

impl ArborAdapter for Bare {
    fn root(&self) -> NodeId {
        NodeId(0)
    }
    fn children(&self, _node: NodeId) -> Vec<NodeId> {
        vec![]
    }
    fn name(&self, _node: NodeId) -> Option<String> {
        None
    }
    fn parent(&self, _node: NodeId) -> Option<NodeId> {
        None
    }
}

/// The one answer of `= "TEXT" | decode(FORMAT) REST`, in its quarb
/// form.
fn decoded(format: &str, text: &str, rest: &str) -> String {
    let text = text.replace('\\', "\\\\").replace('"', "\\\"");
    let query = format!("= \"{text}\" | decode({format}){rest}");
    match quarb::run(&query, &Bare).unwrap_or_else(|e| panic!("{query}: {e}")) {
        QueryResult::Values(vs) => {
            let [one] = vs.as_slice() else {
                panic!("{query}: {} answers", vs.len());
            };
            one.to_quarb()
        }
        QueryResult::Nodes(_) => panic!("{query}: nodes"),
    }
}

fn yaml(text: &str, rest: &str) -> String {
    decoded("yaml", text, rest)
}

fn toml(text: &str, rest: &str) -> String {
    decoded("toml", text, rest)
}

/// The spellings of YAML's core schema: an infinity in three cases,
/// bare or under either sign, and NaN in three cases. (Each was
/// null.)
#[test]
fn every_spelling_of_yaml_is_the_float() {
    let spellings = "{plain: .inf, title: .Inf, upper: .INF, plus: +.inf, plus_title: +.Inf, \
                     plus_upper: +.INF, minus: -.inf, minus_title: -.Inf, minus_upper: -.INF, \
                     nan: .nan, nan_title: .NaN, nan_upper: .NAN}";
    assert_eq!(
        yaml(spellings, ""),
        "%(plain = inf; title = inf; upper = inf; plus = inf; plus_title = inf; plus_upper = inf; \
         minus = -inf; minus_title = -inf; minus_upper = -inf; \"nan\" = nan; nan_title = nan; \
         nan_upper = nan)"
    );
    // JSON has no spelling for them: its form writes null, as it
    // wrote the null
    assert_eq!(
        yaml("{far: .inf, none: .nan, minus: -.inf}", " | json"),
        r#""{\"far\": null, \"none\": null, \"minus\": null}""#
    );
}

/// What YAML has as a text is a text, as at the mount: NaN under a
/// sign, another mix of cases, the bare words, a quoted spelling.
#[test]
fn what_yaml_reads_as_a_text_is_a_text() {
    assert_eq!(
        yaml(
            "{a: +.nan, b: -.nan, c: .Nan, d: .iNf, e: inf, f: nan, g: '.inf', h: \".nan\", \
             i: .infinity, j: -inf, k: NaN, l: Infinity}",
            ""
        ),
        r#"%(a = "+.nan"; b = "-.nan"; c = ".Nan"; d = ".iNf"; e = "inf"; f = "nan"; g = ".inf"; h = ".nan"; i = ".infinity"; j = "-inf"; k = "NaN"; l = "Infinity")"#
    );
}

/// The float of a YAML text is typed, computes and compares, in a
/// list, as a document of its own, in each document of a stream,
/// under the tag `!!float`, through an alias and under a merge key.
#[test]
fn the_floats_of_yaml_compute_and_compare() {
    let shelf = "{far: .inf, none: .nan, near: 1.5}";
    for (text, rest, answer) in [
        (shelf, " | :far | type", r#""float""#),
        (shelf, " | :far + 1", "inf"),
        (shelf, " | :far > 1e308", "true"),
        // NaN equals nothing, itself included
        (shelf, " | :none = :none", "false"),
        // no null: the default is not taken
        (shelf, " | :far ?? 0", "inf"),
        ("[.inf, 2, -.inf, .nan]", "", "@(inf; 2; -inf; nan)"),
        ("[.inf, 2, -.inf, .nan]", " | sum", "nan"),
        ("[.inf, 2, -.inf, .nan]", " | max", "inf"),
        ("[.inf, 2, -.inf, .nan]", " | min", "-inf"),
        ("[.inf, 2, -.inf, .nan]", " | sort", "@(-inf; 2; inf; nan)"),
        (".inf", "", "inf"),
        ("-.inf", "", "-inf"),
        (".nan", " | type", r#""float""#),
        (
            "a: .inf\n---\nb: .nan\n---\n-.inf\n",
            "",
            "@(%(a = inf); %(b = nan); -inf)",
        ),
        (
            "{a: !!float '.inf', b: &far .inf, c: *far, base: &b {x: .nan}, \
             m: {<<: *b, y: !scroll .inf}}",
            "",
            "%(a = inf; b = inf; c = inf; base = %(x = nan); m = %(y = inf; x = nan))",
        ),
    ] {
        assert_eq!(yaml(text, rest), answer, "{text:?}{rest}");
    }
}

/// The six spellings TOML has. (Each was null.)
#[test]
fn every_spelling_of_toml_is_the_float() {
    let spellings = "t = { plain = inf, plus = +inf, minus = -inf, nan = nan, plus_nan = +nan, \
                     minus_nan = -nan }";
    assert_eq!(
        toml(spellings, " | :t"),
        r#"%(plain = inf; plus = inf; minus = -inf; "nan" = nan; plus_nan = nan; minus_nan = nan)"#
    );
    assert_eq!(
        toml(spellings, " | json"),
        r#""{\"t\": {\"plain\": null, \"plus\": null, \"minus\": null, \"nan\": null, \"plus_nan\": null, \"minus_nan\": null}}""#
    );
}

/// The float of a TOML text is typed, computes and compares, under a
/// key, in an array, in the tables of an array and under a table's
/// header; a text that spells the word is a text.
#[test]
fn the_floats_of_toml_compute_and_compare() {
    let list = "list = [inf, 2.0, -inf, nan]";
    for (text, rest, answer) in [
        ("far = inf", "", "%(far = inf)"),
        ("far = inf", " | :far | type", r#""float""#),
        ("far = inf", " | :far + 1", "inf"),
        ("far = inf", " | :far > 1e308", "true"),
        ("none = nan", " | :none = :none", "false"),
        ("far = -inf", " | :far ?? 0", "-inf"),
        (list, " | :list", "@(inf; 2.0; -inf; nan)"),
        (list, " | :list | sum", "nan"),
        (list, " | :list | max", "inf"),
        (list, " | :list | sort", "@(-inf; 2.0; inf; nan)"),
        (
            "a = [{ far = inf }, { far = nan, near = 1.5 }]",
            "",
            "%(a = @(%(far = inf); %(far = nan; near = 1.5)))",
        ),
        (
            "a = 1\nb = 2.5\n[c]\nd = nan\n",
            "",
            "%(a = 1; b = 2.5; c = %(d = nan))",
        ),
        ("word = \"inf\"", " | :word | type", r#""text""#),
    ] {
        assert_eq!(toml(text, rest), answer, "{text:?}{rest}");
    }
}

/// `decode(toml)` reads a date and a time as the mount of the same
/// text reads them (spec: Encodings and digests, "A notation is read
/// out of a text as its mount reads it out of a file"; the user's
/// ruling of 2026-12-23, L98: "(a) - make the time behavior
/// consistent, toml like the rest"): a date-time written with its
/// offset is an instant, and a date-time, a date or a time written
/// with none is the text as it is written. The floats move none of
/// them, in a table that holds one beside them or in an array.
///
/// Until 0.80 the date-time and the date with no offset were
/// instants here, `dt = 1979-05-27T07:32:00; d = 1979-05-27` and
/// `@("instant"; "instant"; "instant"; "text")`, where a mount had
/// their texts. (The quarb-toml crate's own test holds the two
/// readings against each other.)
#[test]
fn the_dates_of_toml_read_as_the_mount_reads_them() {
    let dates = "t = { o = 1979-05-27T07:32:00Z, dt = 1979-05-27T07:32:00, d = 1979-05-27, \
                 t = 07:32:00 }";
    assert_eq!(
        [
            toml(dates, " | :t"),
            toml(
                dates,
                " | :t | @(:o | type; :dt | type; :d | type; :t | type)"
            ),
            // an offset behind UTC, a fraction of a second, no
            // seconds, a space for the `T` with no offset, and a
            // float beside them
            toml(
                "t = { o = 1979-05-27T00:32:00-07:00, f = 1979-05-27T00:32:00.999999-07:00, \
                 m = 1979-05-27T07:32Z, s = 1979-05-27 07:32:00, far = inf }",
                " | :t"
            ),
            toml("stamps = [1979-05-27T07:32:00Z, 1979-05-27, 07:32:00]", ""),
        ],
        [
            r#"%(o = 1979-05-27T07:32:00Z; dt = "1979-05-27T07:32:00"; d = "1979-05-27"; t = "07:32:00")"#,
            r#"@("instant"; "text"; "text"; "text")"#,
            r#"%(o = 1979-05-27T00:32:00-07:00; f = 1979-05-27T00:32:00.999999-07:00; m = 1979-05-27T07:32:00Z; s = "1979-05-27T07:32:00"; far = inf)"#,
            r#"%(stamps = @(1979-05-27T07:32:00Z; "1979-05-27"; "07:32:00"))"#,
        ]
    );
}

/// What else the two read is as it was: the keys in the text's
/// order, a whole number past 64 signed bits a float and one past 64
/// bits the text's refusal, a text that is refused null, and a table
/// that a TOML text writes under the crate's own key for a
/// date-time.
#[test]
fn what_else_decode_reads_is_as_it_was() {
    for (text, rest, answer) in [
        (
            "t = { zeta = 1, alpha = 2, mu = 3 }",
            " | :t | keys",
            r#"@("zeta"; "alpha"; "mu")"#,
        ),
        (
            "v = [0, -7, 9223372036854775807, 0x1F, 0.0, -0.0, 1.5, 1e3, true]",
            "",
            "%(v = @(0; -7; 9223372036854775807; 31; 0.0; -0.0; 1.5; 1000.0; true))",
        ),
        (
            "wide = 18446744073709551615",
            "",
            "%(wide = 1.8446744073709552e+19)",
        ),
        ("wider = 18446744073709551616", "", "null"),
        ("x = 1e999", "", "null"),
        ("x = Inf", "", "null"),
        ("x = [1, 2", "", "null"),
        (
            "x = { \"$__toml_private_datetime\" = \"hello\" }",
            "",
            r#"%(x = "hello")"#,
        ),
        (
            "x = { \"$__toml_private_datetime\" = \"hello\", y = 1 }",
            "",
            r#"%(x = %("$__toml_private_datetime" = "hello"; y = 1))"#,
        ),
    ] {
        assert_eq!(toml(text, rest), answer, "{text:?}{rest}");
    }
    for (text, answer) in [
        (
            "{n: 18446744073709551615, m: -9223372036854775808, z: -0.0, e: 1e3, t: ~, y: yes, \
             o: 0o17}",
            r#"%(n = 1.8446744073709552e+19; m = -9223372036854775808; z = -0.0; e = 1000.0; t = null; y = "yes"; o = 15)"#,
        ),
        ("{0x1F: a, True: b}", r#"%("0x1F" = "a"; True = "b")"#),
        // a key written twice makes the text no YAML
        ("{a: 1, a: 2}", "null"),
        ("a: [1", "null"),
    ] {
        assert_eq!(yaml(text, ""), answer, "{text:?}");
    }
}
