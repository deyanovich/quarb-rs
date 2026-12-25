//! An offset date-time is an instant (the user's ruling AS239 of
//! 2026-12-10): a date and a time with `Z` or a numeric offset, a
//! point of the timeline, as CBOR's tag 0 over the same text is. It
//! was the text it is written as. A local date-time, a local date
//! and a local time say no offset and stay texts.

use quarb_json::{JsonAdapter, Reading};

const READINGS: [Reading; 2] = [Reading::Node, Reading::Property];

/// The answers of a query, each in its quarb form.
fn answers(adapter: &JsonAdapter, query: &str) -> Vec<String> {
    match quarb::run(query, adapter).unwrap_or_else(|e| panic!("{query}: {e}")) {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| adapter.pointer(n)).collect(),
    }
}

/// The offset date-time in the forms TOML writes it (`Z`, an offset
/// behind or ahead of UTC, a fraction of a second, a space for the
/// `T`, small letters, no seconds), the three local forms, a text
/// that spells a date-time, and date-times in an array and in the
/// tables of an array.
const TIMES: &str = "when = 1979-05-27T07:32:00Z
offset = 1979-05-27T00:32:00-07:00
fraction = 1979-05-27T00:32:00.999999-07:00
space = 1979-05-27 07:32:00Z
lower = 1979-05-27t07:32:00z
minutes = 1979-05-27T07:32Z
plus = 1979-05-27T13:02:00+05:30
local_datetime = 1979-05-27T07:32:00
local_date = 1979-05-27
local_time = 07:32:00
text = \"1979-05-27T07:32:00Z\"
stamps = [1979-05-27T07:32:00Z, 1979-05-27, 07:32:00]
[log]
entries = [
    { at = 2026-12-10T10:00:00Z, what = \"ruled\" },
    { at = 2026-12-22T09:00:00+01:00, what = \"built\" },
]
";

/// The offset date-time is an instant and prints as one, at the
/// offset it is written with; the local forms and the quoted text
/// are texts. (All six were `"text"`.)
#[test]
fn an_offset_date_time_is_an_instant() {
    for reading in READINGS {
        let a = quarb_toml::parse_as(TIMES, reading).unwrap();
        assert_eq!(
            answers(
                &a,
                "^ | @(::when | type; ::offset | type; ::local_datetime | type; \
                 ::local_date | type; ::local_time | type; ::text | type)"
            ),
            [r#"@("instant"; "instant"; "text"; "text"; "text"; "text")"#],
            "{reading:?}"
        );
        // its printed form: the instant bare, where the text stood in
        // quotes; the form with no seconds prints them
        assert_eq!(
            answers(
                &a,
                "^ | @(::when; ::offset; ::fraction; ::space; ::lower; ::minutes; ::plus)"
            ),
            ["@(1979-05-27T07:32:00Z; 1979-05-27T00:32:00-07:00; \
                 1979-05-27T00:32:00.999999-07:00; 1979-05-27T07:32:00Z; 1979-05-27T07:32:00Z; \
                 1979-05-27T07:32:00Z; 1979-05-27T13:02:00+05:30)"],
            "{reading:?}"
        );
        assert_eq!(
            answers(&a, "/log/entries/* | ::at | type"),
            [r#""instant""#, r#""instant""#]
        );
        assert_eq!(
            answers(&a, "^ | ::stamps"),
            [r#"@(1979-05-27T07:32:00Z; "1979-05-27"; "07:32:00")"#]
        );
    }
}

/// Arithmetic with a duration, a difference of two, a comparison
/// with a date literal and with another instant, and the parts of
/// the instant read at its own offset.
#[test]
fn the_instant_computes_and_compares() {
    for reading in READINGS {
        let a = quarb_toml::parse_as(TIMES, reading).unwrap();
        for (query, answer) in [
            ("^ | ::when + 1_d", "1979-05-28T07:32:00Z"),
            ("^ | ::when + 12h", "1979-05-27T19:32:00Z"),
            ("^ | ::when - 30min", "1979-05-27T07:02:00Z"),
            ("^ | ::offset + 1_d", "1979-05-28T00:32:00-07:00"),
            ("^ | ::when - 1979-05-27", "7h 32min"),
            ("^ | ::offset - ::when", "0s"),
            ("^ | /log/entries/2::at - /log/entries/1::at", "11d 22h"),
            ("^ | ::when > 1979-01-01", "true"),
            ("^ | ::when < 1979-01-01", "false"),
            ("^ | ::when = 1979-05-27T07:32:00Z", "true"),
            // one point of the timeline under two offsets (it was
            // false, two texts)
            ("^ | ::when = ::offset", "true"),
            ("^ | ::when = ::plus", "true"),
            ("^ | ::when | year", "1979"),
            ("^ | ::when | hour", "7"),
            ("^ | ::offset | hour", "0"),
            ("^ | ::when | epoch", "296638320"),
            ("/log/entries/*[::at > 2026-12-15] | ::what", r#""built""#),
            ("/log/entries/*::at @| max", "2026-12-22T09:00:00+01:00"),
            ("/log/entries/*::at @| min", "2026-12-10T10:00:00Z"),
        ] {
            assert_eq!(answers(&a, query), [answer], "{reading:?}: {query}");
        }
    }
}

/// The node of an offset date-time in the first reading: the instant
/// is its value, and it has no length, as CBOR's instant has none.
/// Its kind, its trait and `:::type` are a text's still, where
/// CBOR's node is of the kind `instant`: the JSON adapter's kinds
/// have no word for an instant.
#[test]
fn the_node_of_an_offset_date_time() {
    let a = quarb_toml::parse(TIMES).unwrap();
    assert_eq!(
        answers(&a, "/when | @(::; :kind; :::type; :traits; :::length)"),
        [r#"@(1979-05-27T07:32:00Z; "instant"; "instant"; @("instant"; "scalar"); null)"#]
    );
    assert_eq!(
        answers(&a, "/stamps/* | ::"),
        ["1979-05-27T07:32:00Z", r#""1979-05-27""#, r#""07:32:00""#]
    );
    assert_eq!(
        answers(&a, "/*[:: > 1979-05-27T07:00:00Z] | :name"),
        [
            r#""when""#,
            r#""offset""#,
            r#""fraction""#,
            r#""space""#,
            r#""lower""#,
            r#""minutes""#,
            r#""plus""#,
            r#""local_datetime""#,
            r#""text""#,
        ]
    );
    // the crate's own key for a date-time is no part of the document
    assert_eq!(answers(&a, "//'$__toml_private_datetime' @| count"), ["0"]);
}

/// A local date-time, a local date and a local time are the texts
/// they are written as, each a node of a text in the first reading,
/// as they were.
#[test]
fn the_local_forms_are_texts() {
    for reading in READINGS {
        let a = quarb_toml::parse_as(TIMES, reading).unwrap();
        assert_eq!(
            answers(&a, "^ | @(::local_datetime; ::local_date; ::local_time)"),
            [r#"@("1979-05-27T07:32:00"; "1979-05-27"; "07:32:00")"#],
            "{reading:?}"
        );
    }
    let a = quarb_toml::parse(TIMES).unwrap();
    let nodes: Vec<String> = ["local_datetime", "local_date", "local_time"]
        .iter()
        .flat_map(|name| {
            answers(
                &a,
                &format!("/{name} | @(::; :kind; :::type; :traits; :::length)"),
            )
        })
        .collect();
    assert_eq!(
        nodes,
        [
            r#"@("1979-05-27T07:32:00"; "string"; "string"; @("string"; "scalar"); 19)"#,
            r#"@("1979-05-27"; "string"; "string"; @("string"; "scalar"); 10)"#,
            r#"@("07:32:00"; "string"; "string"; @("string"; "scalar"); 8)"#,
        ]
    );
}

/// The JSON form of an instant is its text in quotes, which is what
/// the JSON form of the date-time was; only the form written with no
/// seconds reads otherwise, with them (it was
/// `"1979-05-27T07:32Z"`).
#[test]
fn the_json_form_is_the_instants_text() {
    for reading in READINGS {
        let a = quarb_toml::parse_as(TIMES, reading).unwrap();
        for (query, answer) in [
            ("^ | ::when | json", r#""\"1979-05-27T07:32:00Z\"""#),
            ("^ | ::offset | json", r#""\"1979-05-27T00:32:00-07:00\"""#),
            ("^ | ::minutes | json", r#""\"1979-05-27T07:32:00Z\"""#),
            ("^ | ::local_date | json", r#""\"1979-05-27\"""#),
            (
                "/log/entries/1 | json",
                r#""{\"at\": \"2026-12-10T10:00:00Z\", \"what\": \"ruled\"}""#,
            ),
        ] {
            assert_eq!(answers(&a, query), [answer], "{reading:?}: {query}");
        }
    }
    let a = quarb_toml::parse(TIMES).unwrap();
    assert_eq!(
        answers(&a, "/when | json"),
        [r#""\"1979-05-27T07:32:00Z\"""#]
    );
}

/// The four kinds of date and time that TOML writes, each under a
/// key: a date-time with its offset, and a date-time, a date and a
/// time with none.
const KINDS: [(&str, &str); 4] = [
    ("offset_date_time", "1979-05-27T07:32:00-07:00"),
    ("local_date_time", "1979-05-27T07:32:00"),
    ("local_date", "1979-05-27"),
    ("local_time", "07:32:00"),
];

/// A notation is read out of a text as its mount reads it out of a
/// file, so that one notation has one reading (spec: Encodings and
/// digests; the user's ruling of 2026-12-23, L98: "(a) - make the
/// time behavior consistent, toml like the rest"): `decode(toml)`
/// answers what the mount of the same text answers, over the four
/// kinds. A date-time written with its offset is an instant, and a
/// date-time, a date or a time written with none is the text as it
/// is written, which names no moment.
///
/// Until 0.80 `decode(toml)` answered an instant for the date-time
/// and the date written with no offset, where the mount answered
/// their texts.
#[test]
fn decode_reads_the_four_kinds_as_the_mount_reads_them() {
    let mut mounted = Vec::new();
    let mut decoded = Vec::new();
    for (key, written) in KINDS {
        let text = format!("{key} = {written}\n");
        let mount = quarb_toml::parse(&text).unwrap();
        let read = |query: String| answers(&mount, &query).join(" ");
        mounted.push(read(format!("^ | @(::{key}; ::{key} | type)")));
        decoded.push(read(format!(
            "= \"{key} = {written}\" | decode(toml) | @(:{key}; :{key} | type)"
        )));
        eprintln!(
            "{key} = {written}: the mount {}, decode(toml) {}",
            mounted[mounted.len() - 1],
            decoded[decoded.len() - 1]
        );
    }
    // the two readings are one
    assert_eq!(decoded, mounted);
    // and it is this one: an instant where an offset is written, the
    // text where none is
    assert_eq!(
        mounted,
        [
            r#"@(1979-05-27T07:32:00-07:00; "instant")"#,
            r#"@("1979-05-27T07:32:00"; "text")"#,
            r#"@("1979-05-27"; "text")"#,
            r#"@("07:32:00"; "text")"#,
        ]
    );
}
