//! A node-id anchor over a value that can be no id is told (spec:
//! the node-id anchor; the user's ruling of 2026-11-28, relayed by
//! lang, of the eighth item of his sitting: "Agreed, warning,
//! NOT_AN_ID"). `((!x))`, a doubled group around a negation, is the
//! anchor's spelling: it read the boolean, stood on no node, and the
//! condition held for no row, exit 0 and no word said. The answer
//! stays what it was; the anchor is told once, with the count, the
//! first such value and, for a boolean, the negation's spelling.

use std::path::PathBuf;

/// A shelf of three books, the first of them lent. Their ids are 2,
/// 5 and 8.
fn shelf(tag: &str) -> (PathBuf, String) {
    let dir = std::env::temp_dir().join(format!("quarb-not-an-id-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("shelf.json");
    std::fs::write(
        &file,
        r#"{"books": [{"title": "Anna Karenina", "lent": true},
                      {"title": "Resurrection", "lent": false},
                      {"title": "Ivanhoe", "lent": false}]}"#,
    )
    .unwrap();
    let path = file.to_str().unwrap().to_string();
    (dir, path)
}

/// The answer's lines and what was told beside it.
fn told(query: &str, file: &str) -> (Vec<String>, Vec<String>) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args([query, file])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{query}: {}",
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

/// A line: the anchor its site, what it read, what the first most
/// likely meant, and the door.
fn line(anchor: &str, met: &str, meant: &str) -> String {
    format!(
        "warning NOT_AN_ID ({anchor}): '((!…))' is the node-id anchor, and {met}. An id is an \
         integer or a coordinate record{meant}. Spell it another way: qua man NOT_AN_ID"
    )
}

const NEGATION: &str = "; a negation in a group is written '(!x)', and a group around it takes \
                        a space after its first parenthesis, '( (!x) )'";

#[test]
fn a_doubled_group_around_a_negation_is_told() {
    let (_dir, f) = shelf("negation");
    // the books not lent, in one group: two of them
    let (rows, lines) = told("/books/*[(!::lent)]::title", &f);
    assert_eq!(rows, ["Resurrection", "Ivanhoe"]);
    assert_eq!(lines, [""; 0]);
    // in two it is the anchor, and answers none
    let (rows, lines) = told("/books/*[((!::lent))]::title", &f);
    assert_eq!(rows, [""; 0]);
    let three = line(
        "((!::lent))",
        "3 values it read are of a kind that is never an id (the first: a boolean true), which \
         name no node",
        NEGATION,
    );
    assert_eq!(lines, [three.clone()]);
    // the same in a value
    let (rows, lines) = told(
        "/books/* | %(::title; where = ((!::lent)) ? \"in\" : \"out\")",
        &f,
    );
    assert_eq!(
        rows,
        [
            "%(title = \"Anna Karenina\"; where = \"out\")",
            "%(title = \"Resurrection\"; where = \"out\")",
            "%(title = \"Ivanhoe\"; where = \"out\")",
        ]
    );
    assert_eq!(lines, [three]);
    // the group around the negation takes its space
    let (rows, lines) = told("= ( (!(3 > 9)) )", &f);
    assert_eq!(rows, ["true"]);
    assert_eq!(lines, [""; 0]);
    let (rows, lines) = told("= ((!(3 > 9)))", &f);
    assert_eq!(rows, ["null"]);
    assert_eq!(
        lines,
        [line(
            "((!(3 > 9)))",
            "1 value it read is of a kind that is never an id (a boolean false), which names no \
             node",
            NEGATION
        )]
    );
}

#[test]
fn every_kind_that_is_never_an_id_is_counted() {
    let (_dir, f) = shelf("kinds");
    for (query, met, meant) in [
        // a text that writes a number that is no whole one
        (
            "((!\"2.5\"))::title",
            "1 value it read is of a kind that is never an id (text \"2.5\"), which names no \
             node",
            "",
        ),
        // a whole float stands on no node either
        (
            "((!2.0))::title",
            "1 value it read is of a kind that is never an id (a number 2.0), which names no \
             node",
            "",
        ),
        (
            "((!\"abc\"))::title",
            "1 value it read is of a kind that is never an id (text \"abc\"), which names no \
             node",
            "",
        ),
        (
            "((!5_km))::title",
            "1 value it read is of a kind that is never an id (a quantity 5_km), which names no \
             node",
            "",
        ),
        // a record that holds no `id`, and one whose `id` is a text
        // that writes none
        (
            "((! %(title = \"x\")))::title",
            "1 value it read is of a kind that is never an id (a record %(title = \"x\")), \
             which names no node",
            "",
        ),
        (
            "((! %(id = \"five\")))::title",
            "1 value it read is of a kind that is never an id (text \"five\"), which names no \
             node",
            "",
        ),
    ] {
        let (rows, lines) = told(query, &f);
        assert_eq!(rows, [""; 0], "{query}");
        assert_eq!(lines.len(), 1, "{query}: {lines:?}");
        assert!(lines[0].contains(met), "{query}: {lines:?}");
        assert!(
            lines[0].ends_with(&format!(
                "An id is an integer or a coordinate record{meant}. Spell it another way: qua \
                 man NOT_AN_ID"
            )),
            "{query}: {lines:?}"
        );
    }
    // A TEXT THAT WRITES A WHOLE NUMBER IS THE ID IT WRITES, as it
    // is that number in a comparison (the user's ruling of
    // 2026-11-28: "agreed"): a coordinate that came back through a
    // CSV or a program's lines. Alone, in a record's `id`, in a
    // list. (The anchor stood on no node for it, and NOT_AN_ID
    // pointed at the cast.)
    for (query, answer) in [
        ("((!\"5\"))::title", vec!["Resurrection"]),
        ("((! %(id = \"5\")))::title", vec!["Resurrection"]),
        ("((!@(\"2\"; 8)))::title", vec!["Anna Karenina", "Ivanhoe"]),
        ("((!(\"5\" | number)))::title", vec!["Resurrection"]),
        // one no node carries, and a negative one, are silent as the
        // integers they write are
        ("((!\"999\"))::title", vec![]),
        ("((!\"-3\"))::title", vec![]),
    ] {
        let (rows, lines) = told(query, &f);
        assert_eq!(rows, answer, "{query}");
        assert_eq!(lines, [""; 0], "{query}");
    }
    // a list is read item by item: the ids stand, the other is told
    let (rows, lines) = told("((!@(2; true; 8)))::title", &f);
    assert_eq!(rows, ["Anna Karenina", "Ivanhoe"]);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains("1 value it read is of a kind that is never an id (a boolean true)"),
        "{lines:?}"
    );
}

#[test]
fn an_id_no_node_carries_and_a_null_stay_quiet() {
    let (_dir, f) = shelf("quiet");
    for (query, answer) in [
        // an id, a list of them, a coordinate record, a node held
        ("((!2))::title", vec!["Anna Karenina"]),
        ("((!@(2; 8)))::title", vec!["Anna Karenina", "Ivanhoe"]),
        ("((! %(id = 5)))::title", vec!["Resurrection"]),
        ("/books/*[1] | .b | ((!$.b))::title", vec!["Anna Karenina"]),
        // a stale coordinate, a negative one, a null, a record whose
        // `id` is null, an empty list: no node, and nothing to tell
        ("((!999))::title", vec![]),
        ("((!-3))::title", vec![]),
        ("((!null))::title", vec![]),
        ("((! %(id = null)))::title", vec![]),
        ("((!@()))::title", vec![]),
    ] {
        let (rows, lines) = told(query, &f);
        assert_eq!(rows, answer, "{query}");
        assert_eq!(lines, [""; 0], "{query}");
    }
}

#[test]
fn the_page_behind_the_door() {
    let page = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(["man", "NOT_AN_ID"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(page.status.success());
    let page = String::from_utf8_lossy(&page.stdout).to_string();
    assert!(page.starts_with("NOT_AN_ID — warning, spec"), "{page}");
    assert!(page.contains("`( (!x) )`"), "{page}");
}
