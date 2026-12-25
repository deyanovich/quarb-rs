//! `--save` "writes records to a SQLite table or a JSON array", "each
//! record a row, its fields the columns": a table is saved as its
//! rows, as every printed form but the plain one writes it. Until
//! 0.80 a table was saved as ONE row, in SQLite a cell holding the
//! table's Quarb text and in a .json file an array inside the array
//! (the review of 2026-12-17, frontends B7).
//!
//! Every value held here is what the tool printed when the work was
//! built.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-save-rows-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("works.json"),
        r#"{"works":[{"title":"Iliad","price":12.5},{"title":"Odyssey","price":11},{"title":"Aeneid","price":9.5}]}"#,
    )
    .unwrap();
    dir
}

/// Standard output folded to one line; after it, behind ` !! `, what
/// standard error says.
fn qua(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .current_dir(dir)
        .arg("--reproducible")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let fold = |b: &[u8]| {
        String::from_utf8_lossy(b)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let (o, e) = (fold(&out.stdout), fold(&out.stderr));
    if e.is_empty() {
        o
    } else {
        format!("{o} !! {e}")
    }
}

fn file(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name))
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

const TABLE: &str = "/works/* | %(::title; n = ::price) @| #";

#[test]
fn a_table_is_saved_as_its_rows() {
    let d = fixture("rows");
    let mut wrong = Vec::new();
    let mut held = |what: &str, got: String, want: &str| {
        if got != want {
            wrong.push(format!("{what}\n    got:  {got}\n    want: {want}"));
        }
    };
    // what the printed form writes
    held(
        "--json",
        qua(&d, &["--json", TABLE, "works.json"]),
        "[{\"title\": \"Iliad\", \"n\": 12.5}, {\"title\": \"Odyssey\", \"n\": 11.0}, {\"title\": \"Aeneid\", \"n\": 9.5}]",
    );
    // a .json file: the same array
    held(
        "save .json",
        qua(&d, &["--save", "t.json", TABLE, "works.json"]),
        " !! saved 3 row(s) to t.json",
    );
    held(
        "t.json",
        file(&d, "t.json"),
        "[{\"title\": \"Iliad\", \"n\": 12.5}, {\"title\": \"Odyssey\", \"n\": 11.0}, {\"title\": \"Aeneid\", \"n\": 9.5}]",
    );
    // SQLite: a row for each
    held(
        "save .db",
        qua(&d, &["--save", "t.db", TABLE, "works.json"]),
        " !! saved 3 row(s) to t.db",
    );
    held(
        "read .db",
        qua(&d, &["/result/* | %", "t.db"]),
        "%(title = \"Iliad\"; n = 12.5) %(title = \"Odyssey\"; n = 11.0) %(title = \"Aeneid\"; n = 9.5)",
    );
    // the records themselves, as before
    held(
        "save records",
        qua(
            &d,
            &[
                "--save",
                "r.db",
                "/works/* | %(::title; n = ::price)",
                "works.json",
            ],
        ),
        " !! saved 3 row(s) to r.db",
    );
    held(
        "read records",
        qua(&d, &["/result/* | %", "r.db"]),
        "%(title = \"Iliad\"; n = 12.5) %(title = \"Odyssey\"; n = 11) %(title = \"Aeneid\"; n = 9.5)",
    );
    // a list is one value, as before
    held(
        "save a list",
        qua(
            &d,
            &["--save", "l.json", "/works/*::title @| @", "works.json"],
        ),
        " !! saved 1 row(s) to l.json",
    );
    held(
        "l.json",
        file(&d, "l.json"),
        "[[\"Iliad\", \"Odyssey\", \"Aeneid\"]]",
    );
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn the_saved_layer_has_a_row_for_each() {
    let d = fixture("layer");
    let mut wrong = Vec::new();
    let mut held = |what: &str, got: String, want: &str| {
        if got != want {
            wrong.push(format!("{what}\n    got:  {got}\n    want: {want}"));
        }
    };
    held(
        "save .json --prov",
        qua(&d, &["--save", "t.json", "--prov", TABLE, "works.json"]),
        " !! saved 3 row(s) to t.json saved the provenance to t.prov.json",
    );
    held(
        "t.json",
        file(&d, "t.json"),
        "[{\"title\": \"Iliad\", \"n\": 12.5}, {\"title\": \"Odyssey\", \"n\": 11.0}, {\"title\": \"Aeneid\", \"n\": 9.5}]",
    );
    held(
        "t.prov.json",
        file(&d, "t.prov.json"),
        "[{\"title\": [{\"source\": \"works\", \"path\": \"/works/1\", \"field\": \"title\", \"instant\": null, \"instant-from\": null, \"dpid\": null, \"node-digest\": null, \"ancestry-digest\": null, \"subtree-digest\": null, \"claim\": null, \"count\": null, \"at-most\": null, \"query\": null}], \"n\": [{\"source\": \"works\", \"path\": \"/works/1\", \"field\": \"price\", \"instant\": null, \"instant-from\": null, \"dpid\": null, \"node-digest\": null, \"ancestry-digest\": null, \"subtree-digest\": null, \"claim\": null, \"count\": null, \"at-most\": null, \"query\": null}]}, {\"title\": [{\"source\": \"works\", \"path\": \"/works/2\", \"field\": \"title\", \"instant\": null, \"instant-from\": null, \"dpid\": null, \"node-digest\": null, \"ancestry-digest\": null, \"subtree-digest\": null, \"claim\": null, \"count\": null, \"at-most\": null, \"query\": null}], \"n\": [{\"source\": \"works\", \"path\": \"/works/2\", \"field\": \"price\", \"instant\": null, \"instant-from\": null, \"dpid\": null, \"node-digest\": null, \"ancestry-digest\": null, \"subtree-digest\": null, \"claim\": null, \"count\": null, \"at-most\": null, \"query\": null}]}, {\"title\": [{\"source\": \"works\", \"path\": \"/works/3\", \"field\": \"title\", \"instant\": null, \"instant-from\": null, \"dpid\": null, \"node-digest\": null, \"ancestry-digest\": null, \"subtree-digest\": null, \"claim\": null, \"count\": null, \"at-most\": null, \"query\": null}], \"n\": [{\"source\": \"works\", \"path\": \"/works/3\", \"field\": \"price\", \"instant\": null, \"instant-from\": null, \"dpid\": null, \"node-digest\": null, \"ancestry-digest\": null, \"subtree-digest\": null, \"claim\": null, \"count\": null, \"at-most\": null, \"query\": null}]}]",
    );
    held(
        "save .db --prov",
        qua(&d, &["--save", "t.db", "--prov", TABLE, "works.json"]),
        " !! saved 3 row(s) to t.db saved the provenance to t.prov.db",
    );
    held(
        "read .db",
        qua(&d, &["/result/* | %", "t.db"]),
        "%(title = \"Iliad\"; n = 12.5) %(title = \"Odyssey\"; n = 11.0) %(title = \"Aeneid\"; n = 9.5)",
    );
    held(
        "read the layer",
        qua(&d, &["/result/* | %", "t.prov.db"]),
        "%(title = \"?works:/works/1::title\"; n = \"?works:/works/1::price\") %(title = \"?works:/works/2::title\"; n = \"?works:/works/2::price\") %(title = \"?works:/works/3::title\"; n = \"?works:/works/3::price\")",
    );
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}
