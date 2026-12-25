//! Exporter assertions, plus the differential rig: the emitted jq
//! runs through the real `jq` binary and the original Quarb through
//! the engine, over the same document — outputs must agree. Skips
//! gracefully when `jq` is not installed.

use quarb_jq::{export, export_lenient};
use std::process::Command;

const DOC: &str = r#"{
  "books": [
    {"title": "The Histories", "author": "Herodotus", "price": 22.5, "genre": "history"},
    {"title": "Walden", "author": "Thoreau", "price": 9.99, "genre": "essay"},
    {"title": "Candide", "author": "Voltaire", "price": 7.5, "genre": "classic"},
    {"title": "The Peloponnesian War", "author": "Thucydides", "price": 18.0, "genre": "history"}
  ],
  "clerk": {"name": "Ines"}
}"#;

fn x(quarb: &str) -> String {
    export(quarb).unwrap().query
}

#[test]
fn translations() {
    assert_eq!(x("/books/*/title::"), ".books[].title");
    assert_eq!(
        x("/books/*[/price:: < 12]/title::"),
        ".books[] | select(.price < 12).title"
    );
    // (a sum is refused naming `--lenient`: jq's `add` joins texts)
    assert_eq!(
        export_lenient("/books/*/price:: @| sum").unwrap().query,
        "[.books[].price] | add"
    );
    assert_eq!(x("/books/*[2..3]/title::"), ".books[1:3][].title");
    assert_eq!(
        x(r#"/books/* | %(t = /title::; p = /price::)"#),
        ".books[] | {t: .title, p: .price}"
    );
    assert_eq!(
        x("/books/*[/title:: == (/^S/)]/title::"),
        ".books[] | select((.title | test(\"^S\"))).title"
    );
    // a path that opens on an array: jq's `.[]`, where a bare `[]`
    // (which was written) is jq's empty array
    assert_eq!(x("/*/title::"), ".[].title");
    assert_eq!(x("/*"), ".[]");
    assert_eq!(x("/*[2]/title::"), ".[1].title");
}

/// The items of a list are named from one (ruling 2026-11-14): a
/// numeric step is the item, jq's zero-based index, and the note
/// says how the same step reads under an object. `0` and `01` name
/// no item and stay keys.
#[test]
fn a_numeric_step_is_a_list_item() {
    assert_eq!(x("/books/1/title::"), ".books[0].title");
    assert_eq!(x("/books/4"), ".books[3]");
    assert_eq!(x("/2/title::"), ".[1].title");
    assert_eq!(x("/books/0/title::"), ".books.\"0\".title");
    assert_eq!(x("/books/01"), ".books.\"01\"");
    let t = export("/books/1/title::").unwrap();
    // (beside the note every read of a key has)
    assert_eq!(t.notes.len(), 2, "{:?}", t.notes);
    assert!(t.notes[0].contains("numeric step: '/1'"), "{:?}", t.notes);
    assert!(t.notes[0].contains(".\"1\""), "{:?}", t.notes);
    assert_eq!(t.notes[1], quarb_jq::KEY_READ_NOTE);
    let plain = export("/books/*/title::").unwrap();
    assert!(
        !plain.notes.iter().any(|n| n.contains("numeric step")),
        "{:?}",
        plain.notes
    );
}

#[test]
fn refusals() {
    let err = |q: &str| export(q).unwrap_err().to_string();
    assert!(err("//book/title::").contains("'//' axis"));
    assert!(err("/books/*<block>/title::").contains("trait"));
    assert!(err("/a <=> /b[::x = $$0::x]").contains("correlation"));
    assert!(err("/books/* | .t(/title::) | $.t").contains("command"));
    assert!(err("/books/*.rs/x::").contains("glob"));
    assert!(err("/a::head:year || /b::title").contains("a field read after a projection"));
    // an ordinal after a condition counts among what the condition
    // kept; it was written as the ordinal before the condition
    assert!(
        err("/books/*[/author:: = \"Thoreau\"][1]/title::")
            .contains("an ordinal after a condition on one step")
    );
    assert!(
        err("/books/*[/price:: > 8][..2]/title::")
            .contains("an ordinal after a condition on one step")
    );
    assert_eq!(
        x("/books/*[1][/price:: > 8]/title::"),
        ".books[0] | select(.price > 8).title"
    );
    // a negation takes what stands right after it: as a comparison's
    // side it is a truth value, and the refusal says how the
    // comparison is negated
    assert!(
        err("/books/*[!/price:: > 12]/title::")
            .contains("a negation as an operand: '!' takes what stands right after it")
    );
}

#[test]
fn differential_against_jq() {
    if Command::new("jq").arg("--version").output().is_err() {
        eprintln!("skipping: jq binary !installed");
        return;
    }
    let dir = std::env::temp_dir().join("quarb-jq-export-test");
    std::fs::create_dir_all(&dir).unwrap();
    let doc = dir.join("store.json");
    std::fs::write(&doc, DOC).unwrap();

    let adapter = quarb_json::JsonAdapter::parse(DOC).unwrap();
    let cases = [
        "/books/*/title::",
        "/books/*[/price:: < 12]/title::",
        "/books/*[/genre:: = \"history\"]/title::",
        "/books/*[2..3]/title::",
        "/books/*/author:: @| join(\", \")",
        "/books/*[/title:: == (/^S/)]/title::",
        "/clerk/name::",
        "/books/1/title::",
        "/books/4/author::",
        "/books/*[2]/title::",
    ];
    for quarb in cases {
        let filter = export(quarb).unwrap().query;
        let out = Command::new("jq")
            .args(["-r", &filter, doc.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(out.status.success(), "jq failed for {filter}");
        let jq_lines: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::to_string)
            .collect();
        let quarb_lines: Vec<String> = match quarb::run(quarb, &adapter).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
            quarb::QueryResult::Nodes(_) => panic!("expected values for {quarb}"),
        };
        assert_eq!(quarb_lines, jq_lines, "differential mismatch for: {quarb}");
    }
}

/// A literal is written as jq reads it (the review of 2026-11-23): a
/// string through the JSON string encoding, the null as the word. A
/// text stood between quotes as it was, so a quote ended it and a
/// backslash escaped what followed; the null was written as nothing.
#[test]
fn literals_are_written_as_jq_reads_them() {
    assert_eq!(
        export_lenient("/books/*[/tags/1:: = null]/title::")
            .unwrap()
            .query,
        ".books[] | select(.tags[0] == null).title"
    );
    assert_eq!(
        x(r#"/books/*[/title:: = "a\\b"]/p::"#),
        r#".books[] | select(.title == "a\\b").p"#
    );
    assert_eq!(
        x(r#"/books/*[/title:: = "say \"hi\""]/p::"#),
        r#".books[] | select(.title == "say \"hi\"").p"#
    );
    // a regex's backslash stays a backslash to jq's regex
    assert_eq!(
        x(r#"/books/*[/title:: == (/a\\b/)]/p::"#),
        r#".books[] | select((.title | test("a\\\\b"))).p"#
    );
}

/// A Quarb query that does not parse is told as that, not as a
/// syntax error of jq.
#[test]
fn a_query_that_does_not_parse_is_the_parsers_error() {
    let e = export("/books/*[").unwrap_err().to_string();
    assert!(e.starts_with("parse error: "), "{e}");
    assert!(!e.contains("jq syntax error"), "{e}");
}

/// A construct whose jq form answers otherwise is refused by its
/// code, the refusal naming `--lenient`, and written under the option
/// with a warning that names what differs (the user, 2026-11-24:
/// "other exporters: yes, use jq as a model for assumed --lenient"):
/// `unique`, which jq sorts, and `min` and `max`, where jq ranks a
/// null and a text among numbers. (`unique` was written with a note,
/// `min` and `max` with nothing said.)
#[test]
fn the_exporter_refuses_what_answers_otherwise() {
    use quarb_jq::{JqError, export_lenient};
    for (quarb, code, filter, warned) in [
        (
            "/books/*/genre:: @| unique",
            "UNIQUE_NOT_TRANSLATED",
            "[.books[].genre] | unique[]",
            "unique: jq's unique sorts the values",
        ),
        (
            "/books/*/price:: @| min",
            "EXTREME_NOT_TRANSLATED",
            "[.books[].price] | min",
            "min: jq ranks a null below every value",
        ),
        (
            "/books/*/price:: @| max",
            "EXTREME_NOT_TRANSLATED",
            "[.books[].price] | max",
            "max: jq ranks a null below every value",
        ),
    ] {
        match export(quarb) {
            Err(JqError::Lenient(c, reason)) => {
                assert_eq!(c, code, "{quarb}");
                assert!(reason.starts_with(warned), "{quarb}: {reason}");
            }
            other => panic!("{quarb}: expected the refusal, got {other:?}"),
        }
        let t = export_lenient(quarb).unwrap();
        assert_eq!(t.query, filter, "{quarb}");
        assert_eq!(t.warnings.len(), 1, "{quarb}: {:?}", t.warnings);
        assert!(
            t.warnings[0].starts_with(warned),
            "{quarb}: {:?}",
            t.warnings
        );
    }
    // a count is jq's `length`, with no warning; the read before it
    // is told as every read of a key is, and it is the count that
    // shows the difference: jq counts a book with no price, the
    // query does not
    let t = export("/books/*/price:: @| count").unwrap();
    assert!(t.warnings.is_empty(), "{t:?}");
    assert_eq!(t.notes, [quarb_jq::KEY_READ_NOTE], "{t:?}");
    // a sum is not: jq's `add` joins texts, where `@| sum` adds a
    // text that writes a number and passes over one that writes none
    // (lang's finding J4 of 2026-12-18)
    match export("/books/*/price:: @| sum") {
        Err(e) => assert_eq!(
            e.not_translated().map(|(code, _, lenient)| (code, lenient)),
            Some(("SUM_NOT_TRANSLATED", true))
        ),
        other => panic!("expected the refusal, got {other:?}"),
    }
    let t = export_lenient("/books/*/price:: @| sum").unwrap();
    assert_eq!(t.query, "[.books[].price] | add");
    assert_eq!(t.warnings.len(), 1, "{:?}", t.warnings);
}

/// One of the bridge's programs run on a query: whether it answered,
/// what it wrote, what it told.
fn program(exe: &str, args: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(exe)
        .env("QUARB_LOCALE", "C")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

/// The programs tell a refusal and a lenient translation's warning by
/// the lines `qua` prints for them: the code, the bridge, and the
/// tail that opens the manual. (A warning was the bare text, `warning:
/// …`, in both programs.)
#[test]
fn the_programs_tell_by_the_coded_lines() {
    let q = "/books/*/genre:: @| unique";
    let (ok, out, err) = program(env!("CARGO_BIN_EXE_quarb2jq"), &[q]);
    assert!(!ok, "{out}");
    assert_eq!(
        err.trim_end(),
        "error UNIQUE_NOT_TRANSLATED (jq): unique: jq's unique sorts the values, where Quarb \
         keeps them in the order of their first appearance. Or pass --lenient: qua man \
         UNIQUE_NOT_TRANSLATED"
    );
    let (ok, out, err) = program(env!("CARGO_BIN_EXE_quarb2jq"), &["--lenient", q]);
    assert!(ok, "{err}");
    assert_eq!(out, "[.books[].genre] | unique[]\n");
    // (the warning, and after it the note every read of a key has)
    assert_eq!(
        err.trim_end(),
        format!(
            "warning LENIENT_TRANSLATION (jq): unique: jq's unique sorts the values, where \
             Quarb keeps them in the order of their first appearance. The strict form: qua \
             man LENIENT_TRANSLATION\nnote: {}",
            quarb_jq::KEY_READ_NOTE
        )
    );
    // the program that reads jq, the same way
    let (ok, out, err) = program(
        env!("CARGO_BIN_EXE_jq2quarb"),
        &["--lenient", ".clerk | keys"],
    );
    assert!(ok, "{err}");
    assert_eq!(out, "/clerk/*:name @| sort @| @\n");
    assert!(
        err.starts_with("warning LENIENT_TRANSLATION (jq): keys: of an array jq answers")
            && err
                .trim_end()
                .ends_with("The strict form: qua man LENIENT_TRANSLATION"),
        "{err}"
    );
}

/// A comparison that reads the document is told (spec: Bridges, the
/// fifth tolerated difference, read in the export direction): jq's
/// own operator is written, and what jq and Quarb tell apart is said
/// once a query, in the translator's words. It was written in
/// silence (lang's finding of 2026-11-29: `select(.price < 12)` keeps
/// a book with no price, which the query does not answer). A test
/// that a key is not null has an exact form of one line, by the
/// node's kind, and is written so with nothing said.
#[test]
fn a_comparison_is_told_and_a_not_null_test_is_exact() {
    for q in [
        "/books/*[/price:: < 12]/title::",
        r#"/books/*[/genre:: = "history"]/title::"#,
        "/books/*[/price:: = /stock::]/title::",
        // twice in one query: told once
        r#"/books/*[/price:: < 12 && /genre:: != "essay"]/title::"#,
    ] {
        let t = export(q).unwrap();
        assert_eq!(
            t.notes,
            [quarb_jq::KINDS_NOTE, quarb_jq::KEY_READ_NOTE],
            "{q}"
        );
    }
    // nothing compared, nothing said of a comparison
    assert_eq!(
        export("/books/*/title::").unwrap().notes,
        [quarb_jq::KEY_READ_NOTE]
    );
    // not null, by the kind: an array and an object are no value here
    for q in [
        "/books/*[/price:: != null]/title::",
        "/books/*[null != /price::]/title::",
    ] {
        let t = export(q).unwrap();
        assert_eq!(
            t.query,
            ".books[] | select((.price | type | . != \"null\" and . != \"array\" and . != \"object\")).title",
            "{q}"
        );
        assert_eq!(t.notes, [quarb_jq::KEY_READ_NOTE], "{q}");
    }
}

/// The not-null test answers as the query does over a price of every
/// JSON kind, a missing one too (jq's plain `!= null` keeps the array
/// and the object).
#[test]
fn the_not_null_test_agrees_with_jq_over_every_kind() {
    if Command::new("jq").arg("--version").output().is_err() {
        eprintln!("skipping: jq binary !installed");
        return;
    }
    const KINDS: &str = r#"{"books":[{"title":"Histories","price":22.5},
        {"title":"Quixote","price":10},{"title":"Candide"},
        {"title":"Comedy","price":null},{"title":"Iliad","price":[1,2]},
        {"title":"Odyssey","price":{"a":1}},{"title":"Aeneid","price":false},
        {"title":"Hamlet","price":""},{"title":"Faust","price":0}]}"#;
    let dir = std::env::temp_dir().join(format!("quarb-jq-export-kinds-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let doc = dir.join("kinds.json");
    std::fs::write(&doc, KINDS).unwrap();
    let adapter = quarb_json::JsonAdapter::parse(KINDS).unwrap();
    let quarb = "/books/*[/price:: != null]/title::";
    let filter = export(quarb).unwrap().query;
    let out = Command::new("jq")
        .args(["-r", &filter, doc.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "jq failed for {filter}");
    let jq_lines: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .collect();
    let quarb_lines: Vec<String> = match quarb::run(quarb, &adapter).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    };
    assert_eq!(quarb_lines, jq_lines);
    assert_eq!(
        quarb_lines,
        ["Histories", "Quixote", "Aeneid", "Hamlet", "Faust"]
    );
}

/// What the translator writes for jq's own tests of a key, the
/// exporter writes back (lang's finding of 2026-11-29: it refused
/// them, "the 'field' operand", and refused the parentheses the
/// translator puts round a negated path as a path pattern).
#[test]
fn the_translators_forms_are_written_back() {
    for (jq, back) in [
        (
            ".books[] | select(.price == null) | .title",
            ".books[] | select(.price == null).title",
        ),
        (
            ".books[] | select(.price != null) | .title",
            ".books[] | select(.price != null).title",
        ),
        (
            ".books[] | select(.price) | .title",
            ".books[] | select(.price).title",
        ),
        (
            ".books[] | select(has(\"price\")) | .title",
            ".books[] | select(has(\"price\")).title",
        ),
        (
            ".books[] | select(has(\"price\") | not) | .title",
            ".books[] | select((has(\"price\") | not)).title",
        ),
    ] {
        let quarb = quarb_jq::translate(jq).unwrap().query;
        let t = export(&quarb).unwrap();
        assert_eq!(t.query, back, "{jq} -> {quarb}");
        assert!(t.warnings.is_empty(), "{jq}: {t:?}");
        assert_eq!(t.notes, [quarb_jq::KEY_READ_NOTE], "{jq}: {t:?}");
    }
}

/// A path alone in a condition is the presence of its keys, and a
/// test of null is written exactly where a short filter says it
/// (spec: The exporters; the user's ruling of 2026-11-29 on `=
/// null`, relayed by lang: "ok, take your recommendation for the
/// exporter"). Where none says it the exporter refuses by the
/// reason's code, naming `--lenient`, which writes the nearest filter
/// and warns.
#[test]
fn presence_and_the_null_test_are_exact_or_refused() {
    for (q, filter) in [
        (
            "/books/*[/price]/title::",
            r#".books[] | select(has("price")).title"#,
        ),
        (
            "/books/*[!/price]/title::",
            r#".books[] | select((has("price") | not)).title"#,
        ),
        (
            "/books/*[/a/b]/title::",
            r#".books[] | select((has("a") and (.a | type == "object" and has("b")))).title"#,
        ),
        (
            "/books/*[/tags/*]/title::",
            r#".books[] | select((has("tags") and (.tags | (type == "array" or type == "object") and length > 0))).title"#,
        ),
        (
            "/books/*[/price:: = null]/title::",
            r#".books[] | select((has("price") and (.price | type | . == "null" or . == "array" or . == "object"))).title"#,
        ),
        (
            "/books/*[null = /price::]/title::",
            r#".books[] | select((has("price") and (.price | type | . == "null" or . == "array" or . == "object"))).title"#,
        ),
        // a later key is read through an object alone
        (
            "/books/*[/a/b:: != null]/title::",
            r#".books[] | select(((.a | type == "object") and (.a.b | type | . != "null" and . != "array" and . != "object"))).title"#,
        ),
        (
            r#"/books/*[/a/b[:kind != "null"]]/title::"#,
            r#".books[] | select(((.a | type == "object") and .a.b != null)).title"#,
        ),
    ] {
        let t = export(q).unwrap();
        assert_eq!(t.query, filter, "{q}");
        assert!(t.warnings.is_empty(), "{q}: {t:?}");
        assert_eq!(t.notes, [quarb_jq::KEY_READ_NOTE], "{q}: {t:?}");
    }
    // no short exact filter: refused by the code, `--lenient` named
    let code = |q: &str| {
        export(q)
            .unwrap_err()
            .not_translated()
            .map(|(code, _, lenient)| (code, lenient))
    };
    assert_eq!(
        code("/books/*[/tags/1]/title::"),
        Some(("FLAG_NOT_TRANSLATED", true))
    );
    assert_eq!(
        code("/books/*[/tags/1:: = null]/title::"),
        Some(("NULL_TEST_NOT_TRANSLATED", true))
    );
    // under `--lenient` the nearest filter, and what differs
    let t = export_lenient("/books/*[/tags/1:: = null]/title::").unwrap();
    assert_eq!(t.query, ".books[] | select(.tags[0] == null).title");
    assert_eq!(t.warnings.len(), 1, "{t:?}");
    assert!(
        t.warnings[0].starts_with(
            "a test that a key's value is null: jq's '== null' holds for a key that is missing"
        ),
        "{t:?}"
    );
    let t = export_lenient("/books/*[/tags/1]/title::").unwrap();
    assert_eq!(t.warnings.len(), 1, "{t:?}");
    assert!(
        t.warnings[0].starts_with("a path as a condition holds where the path reaches a node"),
        "{t:?}"
    );
    assert!(
        t.query
            .contains("and type != \"array\" and type != \"object\")"),
        "{t:?}"
    );
}

/// Every exact form answers as the query does, checked with jq over
/// two documents: nine books whose price is of every JSON kind and
/// one with none; ten books with a key under a key (an object, a
/// null, a text in the way) and lists.
#[test]
fn the_exact_forms_agree_with_jq() {
    if Command::new("jq").arg("--version").output().is_err() {
        eprintln!("skipping: jq binary !installed");
        return;
    }
    const KINDS: &str = r#"{"books":[{"title":"Histories","price":22.5},
        {"title":"Quixote","price":10},{"title":"Candide"},
        {"title":"Comedy","price":null},{"title":"Iliad","price":[1,2]},
        {"title":"Odyssey","price":{"a":1}},{"title":"Aeneid","price":false},
        {"title":"Hamlet","price":""},{"title":"Faust","price":0}]}"#;
    const DEEP: &str = r#"{"books":[{"title":"A","a":{"b":null}},{"title":"B","a":{"b":1}},
        {"title":"C","a":{}},{"title":"D","a":null},{"title":"E"},
        {"title":"F","a":{"b":[1]}},{"title":"G","a":"text"},{"title":"H","tags":[]},
        {"title":"I","tags":["x"]},{"title":"J","tags":{}}]}"#;
    let dir = std::env::temp_dir().join(format!("quarb-jq-export-exact-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, doc, queries) in [
        (
            "kinds.json",
            KINDS,
            &[
                "/books/*[/price]/title::",
                "/books/*[!(/price)]/title::",
                r#"/books/*[/price[:kind != "null"]]/title::"#,
                r#"/books/*[!/price[:kind != "null"]]/title::"#,
                r#"/books/*[/price[:kind != "null" && :: != false]]/title::"#,
                "/books/*[/price:: = null]/title::",
                "/books/*[/price:: != null]/title::",
                "/books/*[/price::]/title::",
                "/books/*[!/price::]/title::",
            ][..],
        ),
        (
            "deep.json",
            DEEP,
            &[
                "/books/*[/a/b]/title::",
                "/books/*[!/a/b]/title::",
                "/books/*[/a/b:: = null]/title::",
                "/books/*[/a/b:: != null]/title::",
                r#"/books/*[/a/b[:kind != "null"]]/title::"#,
                r#"/books/*[!/a/b[:kind != "null"]]/title::"#,
                r#"/books/*[/a/b[:kind != "null" && :: != false]]/title::"#,
                "/books/*[/a/b::]/title::",
                "/books/*[/tags/*]/title::",
                "/books/*[!/tags/*]/title::",
            ],
        ),
    ] {
        let file = dir.join(name);
        std::fs::write(&file, doc).unwrap();
        let adapter = quarb_json::JsonAdapter::parse(doc).unwrap();
        for quarb in queries {
            let filter = export(quarb).unwrap().query;
            let out = Command::new("jq")
                .args(["-r", &filter, file.to_str().unwrap()])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "jq failed for {filter}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            let jq_lines: Vec<String> = String::from_utf8_lossy(&out.stdout)
                .lines()
                .map(str::to_string)
                .collect();
            let quarb_lines: Vec<String> = match quarb::run(quarb, &adapter).unwrap() {
                quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
                quarb::QueryResult::Nodes(_) => panic!("expected values for {quarb}"),
            };
            assert_eq!(quarb_lines, jq_lines, "{name}: {quarb} as {filter}");
        }
    }
}

/// A comparison over every member, `[/tags/*:: = "x"]`, holds once
/// for a candidate where some member's value does. It was written
/// `select(.tags[] == "x")`, which answers the candidate once a
/// member that holds and stops jq at a candidate with no such key;
/// the exact filter is `any` over the members of what is there, a
/// parent asked to be an object first, and against null the member's
/// kind (so `[/tags/*:: = null]`, refused for an hour, is written
/// exactly).
#[test]
fn a_comparison_over_every_member_is_any() {
    for (q, filter, told) in [
        (
            r#"/books/*[/tags/*:: = "x"]/title::"#,
            r#".books[] | select(any(.tags[]?; . == "x")).title"#,
            true,
        ),
        (
            r#"/books/*["x" = /tags/*::]/title::"#,
            r#".books[] | select(any(.tags[]?; "x" == .)).title"#,
            true,
        ),
        (
            r#"/books/*[/tags/*:: != "x"]/title::"#,
            r#".books[] | select(any(.tags[]?; . != "x")).title"#,
            true,
        ),
        (
            "/books/*[/tags/*:: < 12]/title::",
            ".books[] | select(any(.tags[]?; . < 12)).title",
            true,
        ),
        (
            "/books/*[/tags/*:: = null]/title::",
            r#".books[] | select(any(.tags[]?; type | . == "null" or . == "array" or . == "object")).title"#,
            false,
        ),
        (
            "/books/*[/tags/*:: != null]/title::",
            r#".books[] | select(any(.tags[]?; type | . != "null" and . != "array" and . != "object")).title"#,
            false,
        ),
        (
            r#"/books/*[/a/tags/*:: = "x"]/title::"#,
            r#".books[] | select(((.a | type == "object") and any(.a.tags[]?; . == "x"))).title"#,
            true,
        ),
        (
            r#"/books/*[/*:: = "A"]/title::"#,
            r#".books[] | select(any(.[]?; . == "A")).title"#,
            true,
        ),
        (
            "/books/*[/tags/*:: == (/^x/)]/title::",
            r#".books[] | select(any(.tags[]?; test("^x"))).title"#,
            false,
        ),
    ] {
        let t = export(q).unwrap();
        assert_eq!(t.query, filter, "{q}");
        assert_eq!(
            t.notes.iter().any(|n| n == quarb_jq::KINDS_NOTE),
            told,
            "{q}: {t:?}"
        );
        assert!(t.warnings.is_empty(), "{q}: {t:?}");
    }
    // what is still refused of the null test: an ordinal or a
    // predicate on a step, a wildcard that is not the last step
    for q in [
        "/books/*[/tags/1:: = null]/title::",
        "/books/*[/*/tags:: = null]/title::",
    ] {
        assert_eq!(
            export(q)
                .unwrap_err()
                .not_translated()
                .map(|(code, _, l)| (code, l)),
            Some(("NULL_TEST_NOT_TRANSLATED", true)),
            "{q}"
        );
    }
    if Command::new("jq").arg("--version").output().is_err() {
        eprintln!("skipping: jq binary !installed");
        return;
    }
    // ten books of awkward shapes: a list with a repeated member, a
    // missing key, a text and an object where the list would be, a
    // null and containers among the members, a text in the way of a
    // deeper list, an empty list
    const BOOKS: &str = r#"{"books":[{"title":"A","tags":["x","x"]},{"title":"B","tags":["y"]},
        {"title":"C"},{"title":"D","tags":"text"},
        {"title":"E","tags":[null,[1],{"k":1}]},{"title":"F","a":"text"},
        {"title":"G","a":{"tags":["x"]}},{"title":"H","tags":{"k":"x"}},
        {"title":"I","tags":[5,20]},{"title":"J","tags":[]}]}"#;
    let dir = std::env::temp_dir().join(format!("quarb-jq-export-any-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("books.json");
    std::fs::write(&file, BOOKS).unwrap();
    let adapter = quarb_json::JsonAdapter::parse(BOOKS).unwrap();
    for (quarb, titles) in [
        (r#"/books/*[/tags/*:: = "x"]/title::"#, "A H"),
        (r#"/books/*["x" = /tags/*::]/title::"#, "A H"),
        (r#"/books/*[/tags/*:: != "x"]/title::"#, "B E I"),
        ("/books/*[/tags/*:: = null]/title::", "E"),
        ("/books/*[null = /tags/*::]/title::", "E"),
        ("/books/*[/tags/*:: != null]/title::", "A B H I"),
        (r#"/books/*[/a/tags/*:: = "x"]/title::"#, "G"),
        ("/books/*[/a/tags/*:: = null]/title::", ""),
        (r#"/books/*[/*:: = "A"]/title::"#, "A"),
        (r#"/books/*[!(/tags/*:: = "x")]/title::"#, "B C D E F G I J"),
    ] {
        let filter = export(quarb).unwrap().query;
        let out = Command::new("jq")
            .args(["-r", &filter, file.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "jq failed for {filter}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let jq_lines: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::to_string)
            .collect();
        let quarb_lines: Vec<String> = match quarb::run(quarb, &adapter).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
            quarb::QueryResult::Nodes(_) => panic!("expected values for {quarb}"),
        };
        assert_eq!(quarb_lines, jq_lines, "{quarb} as {filter}");
        assert_eq!(quarb_lines.join(" "), titles, "{quarb}");
    }
}

/// A negated ordering is its ordering negated whole (the user's
/// ruling of 2026-11-29: `(a !op b) === !(a op b)`), over every
/// member too, where none may hold. It was refused as a comparison
/// with no translation. The ordering under it is told as any other.
#[test]
fn a_negated_ordering_is_its_ordering_negated() {
    for (q, filter) in [
        (
            "/books/*[/price:: !< 12]/title::",
            ".books[] | select((.price < 12 | not)).title",
        ),
        (
            "/books/*[/price:: !>= 18]/title::",
            ".books[] | select((.price >= 18 | not)).title",
        ),
        (
            "/books/*[/price:: !< 12 && /price:: > 5]/title::",
            ".books[] | select(((.price < 12 | not) and .price > 5)).title",
        ),
        (
            "/books/*[/tags/*:: !> 12]/title::",
            ".books[] | select((any(.tags[]?; . > 12) | not)).title",
        ),
        (
            "/books/*[12 !> /tags/*::]/title::",
            ".books[] | select((any(.tags[]?; 12 > .) | not)).title",
        ),
        (
            "/books/*[/a/tags/*:: !<= 3]/title::",
            r#".books[] | select((((.a | type == "object") and any(.a.tags[]?; . <= 3)) | not)).title"#,
        ),
    ] {
        let t = export(q).unwrap();
        assert_eq!(t.query, filter, "{q}");
        assert_eq!(
            t.notes,
            [quarb_jq::KINDS_NOTE, quarb_jq::KEY_READ_NOTE],
            "{q}"
        );
        assert!(t.warnings.is_empty(), "{q}: {t:?}");
    }
    if Command::new("jq").arg("--version").output().is_err() {
        eprintln!("skipping: jq binary !installed");
        return;
    }
    // numbers throughout, where the two agree: a list with a member
    // on each side of the bound, a list under it, a missing key, an
    // empty list, a list over it, and a deeper list
    const BOOKS: &str = r#"{"books":[{"title":"A","tags":[5,20],"price":9},
        {"title":"B","tags":[1,2],"price":12},{"title":"C","price":18},
        {"title":"D","tags":[],"price":30},{"title":"E","tags":[30],"price":5},
        {"title":"F","a":{"tags":[2,7]},"price":7}]}"#;
    let dir = std::env::temp_dir().join(format!("quarb-jq-export-neg-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("books.json");
    std::fs::write(&file, BOOKS).unwrap();
    let adapter = quarb_json::JsonAdapter::parse(BOOKS).unwrap();
    for (quarb, titles) in [
        ("/books/*[/price:: !< 12]/title::", "B C D"),
        ("/books/*[/price:: !<= 12]/title::", "C D"),
        ("/books/*[/price:: !> 12]/title::", "A B E F"),
        ("/books/*[/price:: !>= 12]/title::", "A E F"),
        ("/books/*[/tags/*:: !> 12]/title::", "B C D F"),
        ("/books/*[12 !> /tags/*::]/title::", "C D E F"),
        ("/books/*[/a/tags/*:: !<= 3]/title::", "A B C D E"),
        ("/books/*[!(/tags/*:: > 12)]/title::", "B C D F"),
    ] {
        let filter = export(quarb).unwrap().query;
        let out = Command::new("jq")
            .args(["-r", &filter, file.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "jq failed for {filter}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let jq_lines: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::to_string)
            .collect();
        let quarb_lines: Vec<String> = match quarb::run(quarb, &adapter).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
            quarb::QueryResult::Nodes(_) => panic!("expected values for {quarb}"),
        };
        assert_eq!(quarb_lines, jq_lines, "{quarb} as {filter}");
        assert_eq!(quarb_lines.join(" "), titles, "{quarb}");
    }
}

/// A read of a key is told (spec: Bridges, the first tolerated
/// difference, in the export direction): the filter is jq's own
/// read, which answers null for a key that is missing and the
/// container for a key that holds one, where the query answers
/// nothing and null. It was written with nothing said: over a shelf
/// with one book that lacks the key, `[.books[].pages] | length`
/// answers 5 where `/books/*/pages:: @| count` answers 4. Once a
/// query, and none where no key is read. (The review of 2026-12-17,
/// bridges-sql W-2.)
#[test]
fn a_read_of_a_key_is_told() {
    for q in [
        "/books/*/pages:: @| count",
        "/books/*/pages:: @| last",
        "/books/*/read::",
        "/books/*/tags/*[1]::",
        "/books/*/title",
    ] {
        let t = export(q).unwrap();
        assert_eq!(t.notes, [quarb_jq::KEY_READ_NOTE], "{q}");
        assert!(t.warnings.is_empty(), "{q}: {t:?}");
    }
    // no key, no note: a list's items alone
    for q in ["/*", "/*/*::", "/* @| count"] {
        let t = export(q).unwrap();
        assert!(t.notes.is_empty(), "{q}: {:?}", t.notes);
    }
}

/// The translators take their text alike (the review of 2026-12-17,
/// bridges-sql W-6): the operand, or standard input where none is
/// given, and a second operand is refused with the usage line.
/// `jq2quarb` and `xpath2quarb` read no standard input and answered
/// the usage line for it; `sql2quarb` passed over a second operand
/// in silence.
#[test]
fn the_programs_take_an_operand_or_standard_input() {
    use std::io::Write;
    let piped = |exe: &str, text: &str| -> (Option<i32>, String) {
        let mut child = std::process::Command::new(exe)
            .env("QUARB_LOCALE", "C")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        (out.status.code(), String::from_utf8(out.stdout).unwrap())
    };
    let two = |exe: &str, a: &str, b: &str| -> (Option<i32>, String, String) {
        let out = std::process::Command::new(exe)
            .args([a, b])
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8_lossy(&out.stderr).to_string(),
        )
    };
    for (exe, text, written, usage, second) in [
        (
            env!("CARGO_BIN_EXE_jq2quarb"),
            ".a",
            "/a::\n",
            "usage: jq2quarb [--nodes] [--lenient] [FILTER]",
            ".b",
        ),
        (
            env!("CARGO_BIN_EXE_quarb2jq"),
            "/a::",
            ".a\n",
            "usage: quarb2jq [--lenient] [QUERY]",
            "/b::",
        ),
    ] {
        // the operand, and the same text on standard input with the
        // line break a shell closes it with
        let (ok, out, _) = program(exe, &[text]);
        assert!(ok, "{exe}");
        assert_eq!(out, written, "{exe}");
        assert_eq!(
            piped(exe, &format!("{text}\n")),
            (Some(0), written.to_string()),
            "{exe}"
        );
        // a second operand
        let (code, out, err) = two(exe, text, second);
        assert_eq!(code, Some(2), "{exe}");
        assert_eq!(out, "", "{exe}");
        assert_eq!(err, format!("{usage}\n"), "{exe}");
    }
}
