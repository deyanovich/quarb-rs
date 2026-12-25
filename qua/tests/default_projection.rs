//! The default projection is the property with the empty name (the
//! user's ruling of 2026-12-22 in the talk on the digests, relayed
//! by lang, AT3: the record holds it "under the empty key as any
//! property, with no rule of its own for a node that has
//! children"; spec: Digests). So a node's record, `| %`, holds it,
//! `:props` lists it, `::""` reads it, and a bare `::` on a node
//! that has none is told under UNKNOWN_PROPERTY on the terms of any
//! other name.
//!
//! Until 0.80 the record held a node's listed properties alone: an
//! element's was its attributes, a paragraph's was `%()`, and a
//! bare `::` on a node with no value read null with no word.
//!
//! Every text held here is what the tool printed when the ruling
//! was built.

use std::path::{Path, PathBuf};

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-default-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("line.xml"), "<line amount=\"100\">widget</line>\n").unwrap();
    std::fs::write(
        dir.join("b.xml"),
        "<book id=\"1\"><title>Iliad</title><author><name>Homer</name></author></book>\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("sp.json"),
        r#"{"people": [{"full name": "Homer", "id": 1}, {"full name": "Hesiod", "id": 2}]}"#,
    )
    .unwrap();
    std::fs::write(dir.join("e.json"), r#"{"": "anon", "a": 1}"#).unwrap();
    std::fs::write(dir.join("p.md"), "# Anger\n\nSing, O goddess.\n").unwrap();
    std::fs::write(dir.join("t.csv"), "a,b\n1,x\n2,y\n").unwrap();
    dir
}

/// Standard output without its last line end, standard error
/// trimmed, and whether the run succeeded.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .env_remove("QUARB_TRACK")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

/// The answer of a run that said nothing.
fn quiet(dir: &Path, args: &[&str]) -> String {
    let (out, err, good) = qua(dir, args);
    assert!(good, "{args:?}: {err}");
    assert_eq!(err, "", "{args:?}");
    out
}

/// The record holds the default projection under the empty name,
/// first, and `:props` lists it: the specification's own example.
#[test]
fn a_nodes_record_holds_its_default_projection_under_the_empty_name() {
    let d = scratch("record");
    assert_eq!(
        quiet(&d, &["/line | %", "line.xml"]),
        r#"%("" = "widget"; amount = "100")"#
    );
    assert_eq!(
        quiet(&d, &["/line | :props", "line.xml"]),
        "@(::''; ::amount)"
    );
    // a node that has children holds the text of what is under it,
    // with no rule of its own
    assert_eq!(
        quiet(&d, &["/book | %", "b.xml"]),
        r#"%("" = "IliadHomer"; id = "1")"#
    );
    assert_eq!(
        quiet(&d, &["/book/title | %", "b.xml"]),
        r#"%("" = "Iliad")"#
    );
    // a paragraph's record was `%()`
    assert_eq!(
        quiet(&d, &["//paragraph[1] | %", "text:p.md"]),
        r#"%("" = "Sing, O goddess.")"#
    );
    // a node as an item of a record brings the same fields
    assert_eq!(
        quiet(&d, &["/line | %($$_; n = 1)", "line.xml"]),
        r#"%("" = "widget"; amount = "100"; n = 1)"#
    );
    // the record written as JSON holds the empty key
    assert_eq!(
        quiet(&d, &["/book | % | json", "b.xml"]),
        r#"{"": "IliadHomer", "id": "1"}"#
    );
    // a node with no default projection has no such field: an object
    // of a document, a row of a delimited file
    assert_eq!(
        quiet(&d, &["/people/*[1] | %", "sp.json"]),
        r#"%("full name" = "Homer"; id = 1)"#
    );
    assert_eq!(
        quiet(&d, &["/row[1] | %", "t.csv"]),
        r#"%(a = "1"; b = "x")"#
    );
    // and the node's own reading under a table is what it was
    assert_eq!(quiet(&d, &["/line @| #", "line.xml"]), r#"#(@("widget"))"#);
}

/// `::""` is the bare `::`, and a member that a document holds
/// under the empty name is that property.
#[test]
fn the_empty_name_reads_the_default_projection() {
    let d = scratch("name");
    assert_eq!(
        quiet(
            &d,
            &[r#"/line | %(a = ::; b = ::""; c = ::amount)"#, "line.xml"]
        ),
        r#"%(a = "widget"; b = "widget"; c = "100")"#
    );
    assert_eq!(quiet(&d, &["^ | %", "e.json"]), r#"%("" = "anon"; a = 1)"#);
    assert_eq!(
        quiet(&d, &[r#"^ | %(x = ::; y = ::"")"#, "e.json"]),
        r#"%(x = "anon"; y = "anon")"#
    );
}

/// A bare `::` on a node that has no default projection reads null
/// and is told, as a name the node lacks is: at the run's end, where
/// no node read has one. Under a default the read is no evidence,
/// and a counted walk is told the same.
#[test]
fn a_bare_projection_on_a_node_with_no_value_is_told() {
    let d = scratch("told");
    let (out, err, good) = qua(&d, &["/people/* | ::", "sp.json"]);
    assert!(good);
    assert_eq!(out, "null\nnull");
    assert_eq!(
        err,
        "warning UNKNOWN_PROPERTY (::): none of the 2 nodes read has a default projection ('::'); \
         their properties: full name, id. Spell it another way: qua man UNKNOWN_PROPERTY"
    );
    // one node read
    let (_, err, _) = qua(&d, &["/people/*[1] | ::", "sp.json"]);
    assert_eq!(
        err,
        "warning UNKNOWN_PROPERTY (::): the one node read has no default projection ('::'); its \
         properties: full name, id. Spell it another way: qua man UNKNOWN_PROPERTY"
    );
    // a counted walk
    let (out, err, _) = qua(&d, &["/people/*:: @| count", "sp.json"]);
    assert_eq!(out, "2");
    assert_eq!(
        err,
        "warning UNKNOWN_PROPERTY (::): none of the 2 nodes read has a default projection ('::'); \
         their properties: full name, id. Spell it another way: qua man UNKNOWN_PROPERTY"
    );
    // nodes of which some have one: no word
    assert_eq!(quiet(&d, &["//* | :: @| count", "line.xml"]), "1");
    // under a default the read is no evidence
    assert_eq!(
        quiet(&d, &[r#"/people/*[1] | %(a = (:: ?? "none"))"#, "sp.json"]),
        r#"%(a = "none")"#
    );
}
