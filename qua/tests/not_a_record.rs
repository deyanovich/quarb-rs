//! A field read off a value that holds none is told (spec: Fields
//! that are not there; the user's ruling of 2026-11-28, relayed by
//! lang, of the fourth silent answer of his sitting: "OK."). A read
//! by name of a number, a text, a boolean, an instant, a period or a
//! quantity answers null, as it did: a column of JSON still
//! serialized, a program's lines. The run says so once for the name,
//! with their count and the first, and names the way out. A null
//! asks nothing; a record that lacks the field is `UNKNOWN_FIELD`'s.

use std::path::PathBuf;

/// A table whose second column holds a record as JSON text, and a
/// shelf of three books.
fn sources(tag: &str) -> (PathBuf, String, String) {
    let dir = std::env::temp_dir().join(format!("quarb-no-record-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("rows.csv"),
        "id,payload\n1,\"{\"\"total\"\": 12}\"\n2,\"{\"\"total\"\": 30}\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("books.json"),
        r#"{"books": [{"title": "Anna Karenina"}, {"title": "Resurrection"}, {"title": "Ivanhoe"}]}"#,
    )
    .unwrap();
    let rows = dir.join("rows.csv").to_str().unwrap().to_string();
    let books = dir.join("books.json").to_str().unwrap().to_string();
    (dir, rows, books)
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

/// The answer's lines and what was told beside it.
fn told(args: &[&str]) -> (Vec<String>, Vec<String>) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(command_line(args))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let lines = |bytes: &[u8]| -> Vec<String> {
        String::from_utf8_lossy(bytes)
            .lines()
            .map(str::to_string)
            .collect()
    };
    (lines(&out.stdout), lines(&out.stderr))
}

/// A line: the read its site, what was met, the way out and the door.
fn line(name: &str, met: &str) -> String {
    format!(
        "warning NOT_A_RECORD (:{name}): {met}; a record still serialized as text is decoded \
         before the read ('| decode(json) | :{name}'). Spell it another way: qua man \
         NOT_A_RECORD"
    )
}

#[test]
fn a_field_read_off_a_text_is_told() {
    let (_dir, rows, _) = sources("text");
    // a column that holds JSON: the read answers null twice
    let (answer, lines) = told(&["/row::payload | :total", &rows]);
    assert_eq!(answer, ["null", "null"]);
    let csv = line(
        "total",
        "2 values read for the field are no record (the first: text \"{\"total\": 12}\") and \
         answer null",
    );
    assert_eq!(lines, [csv.clone()]);
    // decoded first, the read answers, and nothing is told
    let (answer, lines) = told(&["/row::payload | decode(json) | :total", &rows]);
    assert_eq!(answer, ["12", "30"]);
    assert_eq!(lines, [""; 0]);
    // the same through a regula that holds the text
    let (answer, lines) = told(&["/row | .p(::payload) | $.p:total", &rows]);
    assert_eq!(answer, ["null", "null"]);
    assert_eq!(lines, [csv]);
}

#[test]
fn every_scalar_is_told_and_a_list_item_by_item() {
    let (_dir, rows, _) = sources("scalars");
    for (query, answer, met) in [
        (
            "= 5 | :title",
            "null",
            "1 value read for the field is no record (a number 5) and answers null",
        ),
        (
            "= true | :title",
            "null",
            "1 value read for the field is no record (a boolean true) and answers null",
        ),
        (
            "= 5_km | :title",
            "null",
            "1 value read for the field is no record (a quantity 5_km) and answers null",
        ),
        (
            "= @(\"a\"; \"b\") | :title",
            "@(null; null)",
            "2 values read for the field are no record (the first: text \"a\") and answer null",
        ),
    ] {
        let (rows, lines) = told(&[query, &rows]);
        assert_eq!(rows, [answer], "{query}");
        assert_eq!(lines, [line("title", met)], "{query}");
    }
}

#[test]
fn what_asks_nothing_stays_quiet_and_a_record_keeps_its_own_line() {
    let (_dir, rows, books) = sources("quiet");
    // a null: a field of a missing field
    for query in ["= null | :title", "= %(a = null) | :a:b"] {
        let (answer, lines) = told(&[query, &rows]);
        assert_eq!(answer, ["null"], "{query}");
        assert_eq!(lines, [""; 0], "{query}");
    }
    // a record that lacks the field is told as it was
    let (answer, lines) = told(&["= %(title = \"Anna Karenina\") | :titel", &rows]);
    assert_eq!(answer, ["null"]);
    assert_eq!(
        lines,
        [
            "warning UNKNOWN_FIELD (:titel): no record read here has the field 'titel'; the \
          fields there: title"
        ]
    );
    // a core field's name on a thread that stands on a node reads
    // the node, whatever its topic: no read of the text
    let (answer, lines) = told(&["/row::payload | :name", &rows]);
    assert_eq!(answer, ["row", "row"]);
    assert_eq!(lines, [""; 0]);
    // and a record read for a field it has
    let (answer, lines) = told(&["/books/* | %(::title) | :title", &books]);
    assert_eq!(answer, ["Anna Karenina", "Resurrection", "Ivanhoe"]);
    assert_eq!(lines, [""; 0]);
}

#[test]
fn the_page_behind_the_door() {
    let page = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(["man", "NOT_A_RECORD"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(page.status.success());
    let page = String::from_utf8_lossy(&page.stdout).to_string();
    assert!(page.starts_with("NOT_A_RECORD — warning, spec"), "{page}");
    assert!(page.contains("`| decode(json) | :name`"), "{page}");
}
