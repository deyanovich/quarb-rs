//! Three rulings the user gave on 2026-12-22 while the first use
//! case of an application was built (relayed by lang, L101 to
//! L103): `pivot` over two fields, a star inside a pattern's quotes
//! that matched nothing, and a child node that is no field of the
//! node's record.
//!
//! Every text held here is what the tool printed when the ruling
//! was built.

use std::path::{Path, PathBuf};

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-rulings-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("sp.json"),
        r#"{"people": [{"full name": "Homer", "id": 1}, {"full name": "Hesiod", "id": 2}, {"full name": "a*b", "id": 3}]}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("kinds.json"),
        r#"{"a": 1, "b": null, "c": {"d": 1}, "e": [{"f": 1}], "g": [1, 2], "h": []}"#,
    )
    .unwrap();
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

/// What a refused run said.
fn refused(dir: &Path, args: &[&str]) -> String {
    let (out, err, good) = qua(dir, args);
    assert!(!good, "{args:?}: {out}");
    err
}

/// `pivot` over a table of two columns answers its one row, the
/// row key being absent: the first field is the column key and the
/// second the value, and the table of that row has no index (L101:
/// "it needs to work on unindexed ones as well"). It was refused,
/// "three are needed". A form is such a table, a field's name and
/// its value.
#[test]
fn pivot_over_two_fields_answers_one_row() {
    let d = scratch("pivot");
    let table = r#"= #(@(f; v); %("x"; 1); %("y"; 2)) | pivot"#;
    assert_eq!(quiet(&d, &[table]), "#(@(x; y);\n  %(1; 2))");
    // what the index's twin answers for the same table
    assert_eq!(
        quiet(&d, &[table]),
        quiet(
            &d,
            &[r#"= #(@(f; v); %("x"; 1); %("y"; 2)) | #(--index=@(f)) | unstack"#]
        )
    );
    // a table with no header: the two columns by their places
    assert_eq!(
        quiet(
            &d,
            &[r#"= @(@("Broj zahtjeva"; "ZP-2026-0046"); @("Sustav"; "ERP")) | # | pivot"#]
        ),
        "#(@(\"Broj zahtjeva\"; Sustav);\n  %(\"ZP-2026-0046\"; \"ERP\"))"
    );
    // a stream of records of two fields: the table of one row, as a
    // stream of three fields answers one table
    assert_eq!(
        quiet(
            &d,
            &[
                r#"/people/* | %(f = ::"full name"; v = ::id) @| pivot"#,
                "sp.json"
            ]
        ),
        "#(@(Homer; Hesiod; \"a*b\");\n  %(1; 2; 3))"
    );
    // the paragraph's other rules hold: two values on one cell, a
    // null column key
    assert_eq!(
        refused(&d, &[r#"= #(@(f; v); %("x"; 1); %("x"; 2)) | pivot"#]),
        "error REFUSED (query): refused: pivot: two values for column 'x' (1 and 2); aggregate \
         before the pivot"
    );
    assert_eq!(
        refused(&d, &[r#"= #(@(f; v); %(null; 1)) | pivot"#]),
        "error REFUSED (query): refused: pivot: record 1 has a null column key, and a column \
         has a title: drop the record, or name the key (`?? \"none\"`) before the pivot"
    );
    // one field alone stays refused, and a table with no header of
    // three columns, whose row key has no name
    assert_eq!(
        refused(&d, &[r#"= #(@(f); %("x")) | pivot"#]),
        "error REFUSED (query): refused: pivot: record 1 has 1 field(s); three are needed (row, \
         column, value), or two in every record (column, value)"
    );
    assert_eq!(
        refused(&d, &[r#"= @(@("a"; "x"; 1); @("a"; "y"; 2)) | # | pivot"#]),
        "error REFUSED (query): refused: pivot: value 1 is a list, not a record"
    );
    // three fields read as they did
    assert_eq!(
        quiet(
            &d,
            &[r#"= #(@(k; f; v); %("a"; "x"; 1); %("a"; "y"; 2)) | pivot"#]
        ),
        "#(@(k; x; y);\n  %(\"a\"; 1; 2))"
    );
}

/// A pattern literal whose quoted text holds a star, and which held
/// for no value the run compared with it, is told (L102: "warning
/// if nothing is matched"): STAR_QUOTED names the pattern as written
/// and the spelling with the star outside the quotes. The answer is
/// unchanged, and nothing is said where the pattern held for a
/// value, a star being data there.
#[test]
fn a_star_inside_a_patterns_quotes_that_matched_nothing_is_told() {
    let d = scratch("star");
    let run = |q: &str| {
        let (out, err, good) = qua(&d, &[q, "sp.json"]);
        assert!(good, "{q}: {err}");
        (out, err)
    };
    let (out, err) = run(r#"/people/*[::"full name" == "Hom*"] @| count"#);
    assert_eq!(out, "0");
    assert_eq!(
        err,
        "warning STAR_QUOTED (\"Hom*\"): the pattern '\"Hom*\"' held for no value it was compared with: a star inside the quotes is a star of the text; the star that matches any text stands outside them, '\"Hom\"*'. Move the star out: qua man STAR_QUOTED"
    );
    // the spelling it names matches
    assert_eq!(
        quiet(
            &d,
            &[r#"/people/*[::"full name" == "Hom"*] @| count"#, "sp.json"]
        ),
        "1"
    );
    // one message a pattern, written twice and compared many times
    let (_, twice) =
        run(r#"/people/*[::"full name" == "Hom*" || ::"full name" == "Hom*"] @| count"#);
    assert_eq!(twice, err);
    // a star in the middle, beside a star of the pattern
    let (_, err) = run(r#"/people/*[::"full name" == *"e*d"] @| count"#);
    assert_eq!(
        err,
        "warning STAR_QUOTED (*\"e*d\"): the pattern '*\"e*d\"' held for no value it was compared with: a star inside the quotes is a star of the text; the star that matches any text stands outside them, '*\"e\"*\"d\"'. Move the star out: qua man STAR_QUOTED"
    );
    // the negated comparison is told the same
    let (out, err) = run(r#"/people/*[::"full name" !== "Hes*"] @| count"#);
    assert_eq!(out, "3");
    assert_eq!(
        err,
        "warning STAR_QUOTED (\"Hes*\"): the pattern '\"Hes*\"' held for no value it was compared with: a star inside the quotes is a star of the text; the star that matches any text stands outside them, '\"Hes\"*'. Move the star out: qua man STAR_QUOTED"
    );
    // a star that is data: the pattern held for a value, in silence
    assert_eq!(
        quiet(&d, &[r#"/people/*[::"full name" == "a*b"]::id"#, "sp.json"]),
        "3"
    );
    // a literal of stars alone has no spelling to name
    let (_, err) = run(r#"/people/*[::"full name" == "*"] @| count"#);
    assert_eq!(
        err,
        "warning STAR_QUOTED (\"*\"): the pattern '\"*\"' held for no value it was compared with: a star inside the quotes is a star of the text. Move the star out: qua man STAR_QUOTED"
    );
    // nothing compared, nothing told
    assert_eq!(
        quiet(
            &d,
            &[r#"/nobody/*[::"full name" == "Hom*"] @| count"#, "sp.json"]
        ),
        "0"
    );
}

/// A child that is a node is no property: `:props` does not list it
/// and it is no field of the node's record (L103: "no nodes in | %,
/// only properties"). An explicit read answers null as it did. A
/// member that is null is no field either (L108).
#[test]
fn a_child_node_is_no_field_of_the_nodes_record() {
    let d = scratch("record");
    assert_eq!(
        quiet(&d, &["^ | %", "kinds.json"]),
        "%(a = 1; g = @(1; 2); h = @())"
    );
    assert_eq!(quiet(&d, &["^ | :props", "kinds.json"]), "@(::a; ::g; ::h)");
    // (the member `b` is null: a property with no value is no field
    // of the record and is not listed, whatever the source writes
    // there, the user's ruling of the same day, L108: "agreed, leave
    // out nulls". A read by name answers null, and the document is
    // written with its null.)
    assert_eq!(quiet(&d, &["^ | ::b", "kinds.json"]), "null");
    assert_eq!(
        quiet(&d, &["^ | json", "kinds.json"]),
        r#"{"a": 1, "b": null, "c": {"d": 1}, "e": [{"f": 1}], "g": [1, 2], "h": []}"#
    );
    assert_eq!(
        quiet(&d, &["^ | %(::c; ::e; ::g)", "kinds.json"]),
        "%(c = null; e = null; g = @(1; 2))"
    );
    // the child is reached by navigation, and has its own record
    assert_eq!(quiet(&d, &["/c | %", "kinds.json"]), "%(d = 1)");
    // a node as an item of a record brings its properties alone
    assert_eq!(
        quiet(&d, &["^ | %($$_; n = 1)", "kinds.json"]),
        "%(a = 1; g = @(1; 2); h = @(); n = 1)"
    );
    // a file that is a list of objects, read item by item
    std::fs::write(
        d.join("arr.json"),
        "[{\"a\": 1, \"c\": {\"d\": 1}, \"g\": [1, 2]}]\n",
    )
    .unwrap();
    assert_eq!(
        quiet(&d, &["/*[1] | %", "arr.json"]),
        "%(a = 1; g = @(1; 2))"
    );
    assert_eq!(quiet(&d, &["/*[1] | :props", "arr.json"]), "@(::a; ::g)");
    // YAML through the same reader
    std::fs::write(d.join("k.yaml"), "a: 1\nc:\n  d: 1\ng: [1, 2]\n").unwrap();
    assert_eq!(quiet(&d, &["^ | %", "k.yaml"]), "%(a = 1; g = @(1; 2))");
    // a directory's entries are nodes
    std::fs::create_dir_all(d.join("dd/sub")).unwrap();
    std::fs::write(d.join("dd/f.txt"), "x\n").unwrap();
    assert_eq!(quiet(&d, &["^ | %", "dd/"]), "%()");
    assert_eq!(quiet(&d, &["^ | :props", "dd/"]), "@()");
    // an element's children are no fields of its record either: its
    // attributes are, and its default projection under the empty
    // name (the ruling of the same day on the digests, AT3)
    std::fs::write(
        d.join("b.xml"),
        "<book id=\"1\"><title>Iliad</title><author><name>Homer</name></author></book>\n",
    )
    .unwrap();
    assert_eq!(
        quiet(&d, &["/book | %", "b.xml"]),
        "%(\"\" = \"IliadHomer\"; id = \"1\")"
    );
}
