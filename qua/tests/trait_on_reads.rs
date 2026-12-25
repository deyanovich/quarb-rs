//! A type or a unit wherever data is read (spec: Projection values;
//! the user's ruling of 2026-11-29, relayed by lang: "A property
//! should be interpreted as an instant just like units are:
//! ::length<_km> or ::date<instant>"): glued to the projection a
//! path ends in, on a property push and in a fold's selector, on a
//! read off a slot's node, on a held value. And what the numeric
//! commands and `+` say of the texts they could not read.
//!
//! The trait at a path's end is the projection's own read: it parses
//! to what `/row | ::age<int>` parses to, so its canonical text
//! reads back and a unit there mints as it does on any projection.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-trait-reads-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("typed.csv"),
        "name,age,when\nAda,10,2026-01-05\nBo,9,2025-12-31\nCy,100,2026-01-01\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("spans.json"),
        r#"{"a":[{"id":1,"span":"PT1H"},{"id":2,"span":"2h"},{"id":3,"span":"x"}],"b":[{"k":"60min","label":"hour"},{"k":"PT2H","label":"two"},{"k":"y","label":"none"}]}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("r.json"),
        r#"[{"n":"7","t":"3h"},{"n":"x","t":"abc"},{"n":"3","t":"30min"}]"#,
    )
    .unwrap();
    dir
}

/// The command line of a run. A query that opens with an expression
/// head reads no source, and the tool tells of one named beside it
/// (SOURCE_UNREAD): such a query is run with none, the sources that
/// follow it on the line left out.
fn command_line<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let head = |a: &&str| {
        let a = a.trim_start();
        a.starts_with('=')
            || ((a.starts_with("def ") || a.starts_with("macro ")) && quarb::opens_with_head(a))
    };
    // (an environment is no source: `sh=shell:`, `u=exec:DIR`)
    let environment = |a: &str| a.contains("=shell:") || a.contains("=exec:");
    match args.iter().rposition(head) {
        Some(query) if args[query + 1..].iter().all(|a| !a.starts_with('-')) => {
            let mut line = args[..=query].to_vec();
            line.extend(args[query + 1..].iter().copied().filter(|a| environment(a)));
            line
        }
        _ => args.to_vec(),
    }
}

/// The answer on one line and what the run said beside it.
fn qua(dir: &Path, args: &[&str]) -> (String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .current_dir(dir)
        .args(command_line(args))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{args:?}: {err}");
    (
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .replace('\n', " "),
        err,
    )
}

/// The answer alone, of a run that said nothing.
fn quiet(dir: &Path, query: &str, file: &str) -> String {
    let (out, err) = qua(dir, &[query, file]);
    assert_eq!(err, "", "{query}");
    out
}

#[test]
fn a_trait_at_a_paths_end_is_the_projections_read() {
    let d = fixture("end");
    for (query, answer) in [
        ("/row::age<int>", "10 9 100"),
        ("/row::age<int> @| sum", "119"),
        ("/row::age<int> @| sort | $_", "9 10 100"),
        ("/row::when<instant> | type", "instant instant instant"),
        ("/row::age<text> | type", "text text text"),
        // a unit there mints, as on any projection
        ("/row::age<_km>", "10_km 9_km 100_km"),
        // a navigation in a pipeline
        (r#"/row[::name = "Ada"] | ^/row::age<int>"#, "10 9 100"),
    ] {
        assert_eq!(quiet(&d, query, "typed.csv"), answer, "{query}");
    }
    // what does not read is null, told under the read as written
    let (out, err) = qua(&d, &["/row::name<int>", "typed.csv"]);
    assert_eq!(out, "null null null");
    assert!(
        err.contains(
            "warning NOT_OF_TYPE (::name<int>): '<int>' reads a value as int: 3 values do not \
             read as int (the first: \"Ada\") and answer null."
        ),
        "{err}"
    );
    // in a union each branch keeps its own
    let (out, err) = qua(&d, &["/row::age<int> || /row::name<int>", "typed.csv"]);
    assert_eq!(out, "10 9 100 null null null");
    assert!(err.contains("warning NOT_OF_TYPE (::name<int>)"), "{err}");
}

/// The canonical text of each form is a query, and the same one when
/// it is expanded again. (Held as a read of the topic the trait
/// printed `/row::age | $_<int>`, which no parser takes.)
#[test]
fn the_canonical_text_reads_back() {
    let d = fixture("expand");
    for (query, canonical) in [
        ("/row::age<int>", "/row | ::age<int>"),
        ("/row::age<_km>", "/row | ::age<_km>"),
        ("/row::age<int> @| sum", "/row | ::age<int> @| sum"),
        (
            "/row::when<instant>:year",
            "/row | ::when<instant> | $_:year",
        ),
        (
            "/row::age<int> || /row::name",
            "/row::age<int> || /row::name",
        ),
        (
            "/row | .::age<int> | $.age + 1",
            "/row | .age(::age<int>) | $.age + 1",
        ),
        (
            "/row @|{.::when<instant>} count",
            "/row | .when(::when<instant>) @|{.when} count",
        ),
        (
            "/row | .a(/x::age<int>) | $.a",
            "/row | .a(/x | ::age<int>) | $.a",
        ),
    ] {
        let (expanded, _) = qua(&d, &["--expand", query, "typed.csv"]);
        assert_eq!(expanded, canonical, "{query}");
        let (again, _) = qua(&d, &["--expand", canonical, "typed.csv"]);
        assert_eq!(again, canonical, "{canonical} expanded again");
        assert_eq!(
            qua(&d, &[query, "typed.csv"]),
            qua(&d, &[canonical, "typed.csv"]),
            "{query} and its canonical text"
        );
    }
}

#[test]
fn a_property_push_and_a_selector_take_the_trait() {
    let d = fixture("push");
    for (query, answer) in [
        ("/row | .::age<int> | $.age + 1", "11 10 101"),
        ("/row | .::age<int> @| sort_by($.age) | ::name", "Bo Ada Cy"),
        // the fold's key read as a number: the groups in number order
        (
            "/row @|{.::age<int>} %($.age; n = count) @| sort_by(:age) | :age",
            "9 10 100",
        ),
        (
            "/row @|{.::when<instant>} %($.when; n = count) | :when | type",
            "instant instant instant",
        ),
        ("/row | .::age<_km> | $.age", "10_km 9_km 100_km"),
    ] {
        assert_eq!(quiet(&d, query, "typed.csv"), answer, "{query}");
    }
}

#[test]
fn a_slot_read_and_a_held_value_take_the_trait() {
    let d = fixture("slot");
    // a join's two sides read as numbers: 10 < 100 and 9 < 10, where
    // the two texts order "10" before "9"
    let typed = "/row <=>* /row[$$0::age<int> < ::age<int>] | %(a = $$0::name; b = $$1::name)";
    assert_eq!(
        quiet(&d, typed, "typed.csv"),
        r#"%(a = "Ada"; b = "Cy") %(a = "Bo"; b = "Ada") %(a = "Bo"; b = "Cy")"#
    );
    // a unit on each side: "PT1H" meets "60min", "2h" meets "PT2H";
    // the cells that write no span ("x", "y") answer null and are
    // told, a unit on a read telling as a type does
    let (out, err) = qua(
        &d,
        &[
            "/a/* <=> /b/*[$$0::span<_min> = ::k<_min>] | %(id = $$0::id; l = $$1::label)",
            "spans.json",
        ],
    );
    assert_eq!(out, r#"%(id = 1; l = "hour") %(id = 2; l = "two")"#);
    for line in [
        "warning NOT_OF_TYPE (::k<_min>): '<_min>' reads a value as a quantity in min: 2 \
         values do not read as a quantity in min (the first: \"y\") and answer null.",
        "warning NOT_OF_TYPE ($$0::span<_min>): '<_min>' reads a value as a quantity in min: \
         3 values do not read as a quantity in min (the first: \"x\") and answer null.",
    ] {
        assert!(err.contains(line), "{err}");
    }
    // a type on a held value casts it
    assert_eq!(
        quiet(&d, "/row | .a(::age) | $.a<int> + 1", "typed.csv"),
        "11 10 101"
    );
    assert_eq!(
        quiet(&d, "/row | .n | $.n::age<int> + 1", "typed.csv"),
        "11 10 101"
    );
    let (out, err) = qua(&d, &["/row | .a(::name) | $.a<int>", "typed.csv"]);
    assert_eq!(out, "null null null");
    assert!(
        err.contains("warning NOT_OF_TYPE ($.a<int>): '<int>' reads a value as int: 3 values"),
        "{err}"
    );
}

/// A numeric command reads a number, a span or a quantity out of a
/// text; a text that writes none was left out and nothing was said,
/// so a sum over a column with one bad cell looked whole.
#[test]
fn a_numeric_command_tells_the_texts_it_left_out() {
    let d = fixture("reducers");
    for (query, answer, command) in [
        ("/*::n @| sum", "10", "sum"),
        ("/*::n @| mean", "5.0", "mean"),
        ("/*::n @| median", "5.0", "median"),
        ("/*::n @| max", "7", "max"),
        ("/*::n @| prod", "21", "prod"),
        ("/*::t @| sum", "3.5_h", "sum"),
    ] {
        let (out, err) = qua(&d, &[query, "r.json"]);
        assert_eq!(out, answer, "{query}");
        assert!(
            err.contains(&format!(
                "warning NOT_NUMERIC (pipeline): {command} reads numbers and quantities: 1 \
                 value is of another kind (text \""
            )),
            "{query}: {err}"
        );
        assert!(err.contains("and was left out"), "{query}: {err}");
    }
    // a count is no numeric command, and texts that all read say
    // nothing
    assert_eq!(quiet(&d, "/*::n @| count", "r.json"), "3");
    assert_eq!(quiet(&d, "/row::age @| sum", "typed.csv"), "119");
}

/// `+` between two texts adds what they write (the user's ruling of
/// 2026-11-29, relayed by lang: "yes, that's 2.5_h - the + implicitly
/// wants a sum. However I would add a warning here that for string
/// concatenation ++ should be used", its trigger "agreed, only in
/// cases where it might be legitimate confusion"): told where a
/// quoted text stands on a side, or where a text writes nothing to
/// add.
#[test]
fn a_sum_of_two_texts_points_at_the_concatenation() {
    let d = fixture("added");
    const POINTER: &str = "it adds what they write, a number, a span or a quantity, and is null \
                           where one writes none; two texts are joined with '++'.";
    for (query, file, answer, site) in [
        (r#"= "abc" + "def""#, "r.json", "null", r#""abc" + "def""#),
        (r#"= "3" + "4""#, "r.json", "7", r#""3" + "4""#),
        (
            r#"= "2h" + "30min""#,
            "r.json",
            "2.5_h",
            r#""2h" + "30min""#,
        ),
        (
            "/row | ::name + ::name",
            "typed.csv",
            "null null null",
            "::name + ::name",
        ),
        (
            r#"/row | ::age + "1""#,
            "typed.csv",
            "11 10 101",
            r#"::age + "1""#,
        ),
    ] {
        let (out, err) = qua(&d, &[query, file]);
        assert_eq!(out, answer, "{query}");
        assert!(
            err.contains(&format!(
                "warning TEXTS_ADDED ({site}): '+' stood between two texts"
            )),
            "{query}: {err}"
        );
        assert!(err.contains(POINTER), "{query}: {err}");
    }
    // two reads that both write numbers are a sum and nothing else;
    // a number on a side is no confusion
    assert_eq!(quiet(&d, "/row | ::age + ::age", "typed.csv"), "20 18 200");
    assert_eq!(quiet(&d, r#"= "2" + 3"#, "r.json"), "5");
    // and the concatenation joins
    assert_eq!(
        quiet(&d, r#"/row | ::name ++ "x""#, "typed.csv"),
        "Adax Box Cyx"
    );
}

/// An expression in a value's brackets is read once: what it raises
/// is counted once. It was read to learn that it spells an ordinal
/// and read again by the brackets, so one addition of two texts was
/// told "2 times" (the review of 2026-12-17, evaluation W5).
#[test]
fn a_computed_index_is_read_once() {
    let d = fixture("index-once");
    for query in [
        r#"= @(10;20;30;40) | .a("1") | $_[$.a + "2"]"#,
        r#"= @(10;20;30;40) | .a("1") | .l($_) | $.l[$.a + "2"]"#,
    ] {
        let (out, err) = qua(&d, &[query, "r.json"]);
        assert_eq!(out, "30", "{query}");
        assert!(
            err.contains(
                r#"warning TEXTS_ADDED ($.a + "2"): '+' stood between two texts ("1" and "2"): "#
            ),
            "{query}: {err}"
        );
        assert!(!err.contains("times"), "{query}: {err}");
    }
    // the brackets still read what they did: an ordinal, a list of
    // ordinals, a range by its bounds, and a value that spells none
    // as a condition judged once
    for (query, answer) in [
        ("= @(10;20;30;40) | $_[@(2; 4)]", "@(20; 40)"),
        ("= @(10;20;30;40) | .p(3) | $_[$.p]", "30"),
        ("= @(10;20;30;40) | $_[1..(1 + 1)]", "@(10; 20)"),
        (
            r#"= @(10;20;30;40) | .k("x") | $_[$.k]"#,
            "@(10; 20; 30; 40)",
        ),
        (
            r#"= #(@(a; b); %(1; 2); %(3; 4)) | .r(2) | $_[$.r; "b"]"#,
            "4",
        ),
    ] {
        let (out, err) = qua(&d, &[query, "r.json"]);
        assert_eq!(out, answer, "{query}");
        assert_eq!(err, "", "{query}");
    }
}

/// The subject of a match is read once: by the filter that judges
/// it, which hands it to the read of the match's groups. It was read
/// again for the groups, so what the read raised was counted twice
/// on every thread the filter kept (the review of 2026-12-17,
/// evaluation W5, its second half).
#[test]
fn a_matchs_subject_is_read_once() {
    let d = fixture("match-once");
    for query in [
        r#"= "ab" | .a("1") | [($.a + "2") == (/(3)/)] | $1"#,
        r#"= "ab" | .a("1") @| [($.a + "2") == (/(3)/)] | $1"#,
    ] {
        let (out, err) = qua(&d, &[query, "r.json"]);
        assert_eq!(out, "3", "{query}");
        assert!(
            err.contains(
                r#"warning TEXTS_ADDED ($.a + "2"): '+' stood between two texts ("1" and "2"): "#
            ),
            "{query}: {err}"
        );
        assert!(!err.contains("times"), "{query}: {err}");
    }
    // the groups are what they were, numbered and named, of the
    // last comparison that matched
    for (query, answer) in [
        (
            r#"= "ab-12" | [$_ == (/^(\w+)-(\d+)$/)] | @($1; $2)"#,
            r#"@("ab"; "12")"#,
        ),
        (
            r#"= "ab-12" | [$_ == (/(?<w>\w+)-(?<n>\d+)/)] | %+"#,
            r#"%(w = "ab"; n = "12")"#,
        ),
        (
            r#"= "ab-12" | [$_ == (/^(a\w)/) && $_ == (/(\d)$/)] | $1"#,
            "2",
        ),
    ] {
        assert_eq!(quiet(&d, query, "r.json"), answer, "{query}");
    }
}
