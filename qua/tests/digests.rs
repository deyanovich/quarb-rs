//! The three digests of a node (spec: Digests; the user's rulings of
//! 2026-12-22, AT3: "Let's do digests in 0.80."): `:node-digest`
//! over the node's record, `:ancestry-digest` over the records of
//! the node and of every node above it, `:subtree-digest` over the
//! node and every node below it. Each is a SHA-256 written ``
//! and 64 hexadecimal characters in lower case, of a text that the
//! specification states: the record as canonical JSON by RFC 8785,
//! each value an array of its type's word and its text, a number of
//! either type under the one word `number`.
//!
//! The texts and the lines are written out here and hashed whole by
//! the engine's `sha256`, so a digest whose writer drifts from the
//! specification fails; the specification's example is held to the
//! system's `sha256sum` of its text.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("qua-digests-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    // the specification's example, a document of its own
    write("line.xml", r#"<line amount="100">widget</line>"#);
    write(
        "shelf.xml",
        r#"<shelf place="Athens"><work books="24">Iliad</work><work books="9">Histories</work></shelf>"#,
    );
    // one property of the shelf changed
    write(
        "moved.xml",
        r#"<shelf place="Halicarnassus"><work books="24">Iliad</work><work books="9">Histories</work></shelf>"#,
    );
    write(
        "iliad.json",
        r#"{"title": "Iliad", "author": "Homer", "books": 24, "heroes": ["Achilles", "Hector"]}"#,
    );
    // the same data, its keys in another order
    write(
        "iliad-keys.json",
        r#"{"heroes": ["Achilles", "Hector"], "books": 24, "author": "Homer", "title": "Iliad"}"#,
    );
    // the list in another order: other data
    write(
        "iliad-heroes.json",
        r#"{"title": "Iliad", "author": "Homer", "books": 24, "heroes": ["Hector", "Achilles"]}"#,
    );
    write("emma.json", r#"{"title": "Emma", "author": "Austen"}"#);
    write(
        "emma-null.json",
        r#"{"title": "Emma", "note": null, "author": "Austen"}"#,
    );
    write("way-km.json", r#"{"road": {"way_km": 1}}"#);
    write("way-m.json", r#"{"road": {"way_m": 1000}}"#);
    write(
        "works.csv",
        "title,author,books\nIliad,Homer,24\nHistories,Herodotus,9\nEmma,Austen,\n",
    );
    write(
        "works-turned.csv",
        "title,author,books\nEmma,Austen,\nHistories,Herodotus,9\nIliad,Homer,24\n",
    );
    write(
        "proem.txt",
        "Sing, goddess, the wrath of Achilles\nPeleus' son\nSing, goddess, the wrath of Achilles\n",
    );
    dir
}

/// The subtree digest of a node by the formula: its node digest's
/// line, then the children's lines as given, every line ended by a
/// line feed.
fn nested(own: &str, lines: &[String]) -> String {
    let mut text = format!("{own}\n");
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    sha(&text)
}

/// The children of the one node that `path` selects, as the tool
/// answers them: each child's name and its subtree digest, in the
/// order the reader lists them.
fn children(dir: &Path, path: &str, sources: &[&str]) -> Vec<(String, String)> {
    let of = |field: &str| {
        let query = format!("{path}/* | :{field}");
        let mut args = vec![query.as_str()];
        args.extend(sources);
        lines(dir, &args)
    };
    let (names, digests) = (of("name"), of("subtree-digest"));
    assert_eq!(names.len(), digests.len(), "{path}");
    names.into_iter().zip(digests).collect()
}

/// The lines of children that their source holds as a set under
/// names: `"name" digest`, in the order of the names.
fn members(mut children: Vec<(String, String)>) -> Vec<String> {
    children.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
    children
        .into_iter()
        .map(|(name, digest)| format!("{} {digest}", quarb::Value::Str(name).to_json()))
        .collect()
}

/// The lines of children that their source orders and names.
fn elements(children: Vec<(String, String)>) -> Vec<String> {
    children
        .into_iter()
        .map(|(name, digest)| format!("{} {digest}", quarb::Value::Str(name).to_json()))
        .collect()
}

/// The lines of children that their source neither orders nor names:
/// their digests in ascending order, as written.
fn unordered(children: Vec<(String, String)>) -> Vec<String> {
    let mut digests: Vec<String> = children.into_iter().map(|(_, d)| d).collect();
    digests.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    digests
}

fn qua(dir: &Path, args: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout).unwrap().trim().to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let (success, out, err) = qua(dir, args);
    assert!(success, "{args:?}: {err}");
    out
}

/// The answer's lines, one a thread.
fn lines(dir: &Path, args: &[&str]) -> Vec<String> {
    ok(dir, args).lines().map(str::to_string).collect()
}

/// The three digests, node, ancestry and subtree, of each node that
/// `path` selects over the sources.
fn three(dir: &Path, path: &str, sources: &[&str]) -> Vec<[String; 3]> {
    let of = |field: &str| {
        let query = format!("{path} | :{field}");
        let mut args = vec![query.as_str()];
        args.extend(sources);
        lines(dir, &args)
    };
    let (node, ancestry, subtree) = (
        of("node-digest"),
        of("ancestry-digest"),
        of("subtree-digest"),
    );
    assert!(node.len() == ancestry.len() && node.len() == subtree.len());
    node.into_iter()
        .zip(ancestry)
        .zip(subtree)
        .map(|((n, a), s)| [n, a, s])
        .collect()
}

/// A digest as it is written, of a text hashed here.
fn sha(text: &str) -> String {
    quarb::sha256_hex(text.as_bytes())
}

/// The specification's own example: the record of the element
/// `<line amount="100">widget</line>` is `%("" = "widget"; amount =
/// "100")`, and the text that is hashed for it is the one below.
#[test]
fn the_specifications_example() {
    const TEXT: &str = r#"{"":["text","widget"],"amount":["text","100"]}"#;
    let d = fixture("example");
    let node = sha(TEXT);
    // (the same by the system's `sha256sum` of the text)
    assert_eq!(
        node,
        "9bc05ec3342333ff548297ff395d96e1f0fa414cd6456ed3c26aa88ca1eafba9"
    );
    assert_eq!(ok(&d, &["/line | :node-digest", "line.xml"]), node);
    // the element has no children: its subtree digest is its node
    // digest
    assert_eq!(ok(&d, &["/line | :subtree-digest", "line.xml"]), node);
    // the document above it holds the element's text as its default
    // projection and has no property
    let root = sha(r#"{"":["text","widget"]}"#);
    assert_eq!(ok(&d, &["^ | :node-digest", "line.xml"]), root);
    // a root's ancestry digest is its node digest; the element's is
    // the SHA-256 of two lines
    assert_eq!(ok(&d, &["^ | :ancestry-digest", "line.xml"]), root);
    assert_eq!(
        ok(&d, &["/line | :ancestry-digest", "line.xml"]),
        sha(&format!("{root}\n{node}\n"))
    );
    // the document's subtree digest: its node digest's line, then the
    // element's line under its name
    assert_eq!(
        ok(&d, &["^ | :subtree-digest", "line.xml"]),
        sha(&format!("{root}\n\"line\" {node}\n"))
    );
    // a digest is a field as any other: in a record, in a condition
    assert_eq!(
        ok(&d, &["/line | %(:name; d = :node-digest)", "line.xml"]),
        format!("%(name = \"line\"; d = \"{node}\")")
    );
    assert_eq!(
        ok(
            &d,
            &[
                &format!("//*[:node-digest = \"{node}\"] | :name"),
                "line.xml"
            ]
        ),
        "line"
    );
}

/// The text of a JSON file's records: an object's members under
/// their names in the RFC's order, a list of scalars as one
/// list-valued property, a scalar's own value under the empty name.
/// Members under their keys stand in the order of their names, a
/// list's items in the list's order with no name.
#[test]
fn the_three_fields_over_a_json_file() {
    let d = fixture("json");
    let f = "iliad.json";
    let n_root = sha(concat!(
        r#"{"author":["text","Homer"],"books":["number","24"],"#,
        r#""heroes":["list",[["text","Achilles"],["text","Hector"]]],"#,
        r#""title":["text","Iliad"]}"#
    ));
    let n_title = sha(r#"{"":["text","Iliad"]}"#);
    let n_author = sha(r#"{"":["text","Homer"]}"#);
    let n_books = sha(r#"{"":["number","24"]}"#);
    let n_heroes = sha("{}");
    let n_achilles = sha(r#"{"":["text","Achilles"]}"#);
    let n_hector = sha(r#"{"":["text","Hector"]}"#);
    assert_eq!(ok(&d, &["^ | :node-digest", f]), n_root);
    // (the members as the file wrote them)
    assert_eq!(
        lines(&d, &["/* | :node-digest", f]),
        [
            n_title.clone(),
            n_author.clone(),
            n_books.clone(),
            n_heroes.clone()
        ]
    );
    assert_eq!(
        lines(&d, &["/heroes/* | :node-digest", f]),
        [n_achilles.clone(), n_hector.clone()]
    );
    // the chain
    let a_heroes = sha(&format!("{n_root}\n{n_heroes}\n"));
    assert_eq!(ok(&d, &["^ | :ancestry-digest", f]), n_root);
    assert_eq!(
        ok(&d, &["/title | :ancestry-digest", f]),
        sha(&format!("{n_root}\n{n_title}\n"))
    );
    assert_eq!(ok(&d, &["/heroes | :ancestry-digest", f]), a_heroes);
    assert_eq!(
        lines(&d, &["/heroes/* | :ancestry-digest", f]),
        [
            sha(&format!("{a_heroes}\n{n_achilles}\n")),
            sha(&format!("{a_heroes}\n{n_hector}\n"))
        ]
    );
    // the nesting: every line ended by a line feed
    let s_heroes = sha(&format!("{n_heroes}\n{n_achilles}\n{n_hector}\n"));
    assert_eq!(ok(&d, &["/title | :subtree-digest", f]), n_title);
    assert_eq!(ok(&d, &["/heroes | :subtree-digest", f]), s_heroes);
    assert_eq!(
        ok(&d, &["^ | :subtree-digest", f]),
        sha(&format!(
            "{n_root}\n\"author\" {n_author}\n\"books\" {n_books}\n\"heroes\" {s_heroes}\n\
             \"title\" {n_title}\n"
        ))
    );
}

/// Two JSON files that hold the same data in another key order
/// digest alike, node by node; a list in another order is other data.
#[test]
fn two_json_files_in_another_key_order_digest_alike() {
    let d = fixture("keys");
    for path in ["^", "/title", "/author", "/books", "/heroes", "/heroes/*"] {
        assert_eq!(
            three(&d, path, &["iliad.json"]),
            three(&d, path, &["iliad-keys.json"]),
            "{path}"
        );
    }
    // the list turned: the list's own record is empty and stands,
    // the items change places, so its subtree digest moves, and the
    // root's record, which holds the list as a property, with it
    let (a, b) = (
        three(&d, "/heroes", &["iliad.json"]),
        three(&d, "/heroes", &["iliad-heroes.json"]),
    );
    assert!(
        a[0][0] == b[0][0] && a[0][1] != b[0][1] && a[0][2] != b[0][2],
        "{a:?} {b:?}"
    );
    let (a, b) = (
        three(&d, "^", &["iliad.json"]),
        three(&d, "^", &["iliad-heroes.json"]),
    );
    assert!(a[0].iter().zip(&b[0]).all(|(a, b)| a != b), "{a:?} {b:?}");
}

/// An XML file: an element's record is its text under the empty name
/// and its attributes; the elements of a document stand in the
/// document's order under their names.
#[test]
fn the_three_fields_over_an_xml_file() {
    let d = fixture("xml");
    let n_root = sha(r#"{"":["text","IliadHistories"]}"#);
    let n_shelf = sha(r#"{"":["text","IliadHistories"],"place":["text","Athens"]}"#);
    let n_iliad = sha(r#"{"":["text","Iliad"],"books":["text","24"]}"#);
    let n_histories = sha(r#"{"":["text","Histories"],"books":["text","9"]}"#);
    let a_shelf = sha(&format!("{n_root}\n{n_shelf}\n"));
    let s_shelf = sha(&format!(
        "{n_shelf}\n\"work\" {n_iliad}\n\"work\" {n_histories}\n"
    ));
    assert_eq!(
        three(&d, "^", &["shelf.xml"]),
        [[
            n_root.clone(),
            n_root.clone(),
            sha(&format!("{n_root}\n\"shelf\" {s_shelf}\n"))
        ]]
    );
    assert_eq!(
        three(&d, "//*", &["shelf.xml"]),
        [
            [n_shelf.clone(), a_shelf.clone(), s_shelf.clone()],
            [
                n_iliad.clone(),
                sha(&format!("{a_shelf}\n{n_iliad}\n")),
                n_iliad.clone()
            ],
            [
                n_histories.clone(),
                sha(&format!("{a_shelf}\n{n_histories}\n")),
                n_histories.clone()
            ],
        ]
    );
}

/// A change of a property moves the node digest of its node, the
/// ancestry digests of the node and of the nodes beneath it, the
/// subtree digests of the node and of the nodes above it, and nothing
/// else.
#[test]
fn a_change_of_a_property_moves_what_is_taken_over_it() {
    let d = fixture("moved");
    let all = |file: &str| {
        let mut nodes = three(&d, "^", &[file]);
        nodes.extend(three(&d, "//*", &[file]));
        nodes
    };
    let (before, after) = (all("shelf.xml"), all("moved.xml"));
    // [node, ancestry, subtree] of the document, the shelf, whose
    // `place` changed, and its two works
    let moved: Vec<[bool; 3]> = before
        .iter()
        .zip(&after)
        .map(|(b, a)| [b[0] != a[0], b[1] != a[1], b[2] != a[2]])
        .collect();
    assert_eq!(
        moved,
        [
            [false, false, true],
            [true, true, true],
            [false, true, false],
            [false, true, false],
        ]
    );
}

/// A CSV file: a row's record is its cells under the header's names,
/// an empty cell no field. The file orders its rows, and `row` is the
/// reader's word for each and no name the file gives: the rows stand
/// in the file's order and bear no name.
#[test]
fn the_three_fields_over_a_csv_file() {
    let d = fixture("csv");
    let f = "works.csv";
    let n_root = sha("{}");
    let rows = [
        sha(r#"{"author":["text","Homer"],"books":["text","24"],"title":["text","Iliad"]}"#),
        sha(r#"{"author":["text","Herodotus"],"books":["text","9"],"title":["text","Histories"]}"#),
        // the empty cell is no part
        sha(r#"{"author":["text","Austen"],"title":["text","Emma"]}"#),
    ];
    assert_eq!(
        three(&d, "^", &[f]),
        [[
            n_root.clone(),
            n_root.clone(),
            sha(&format!(
                "{n_root}\n{}\n{}\n{}\n",
                rows[0], rows[1], rows[2]
            ))
        ]]
    );
    // the same rows in another order are another file
    assert_ne!(
        ok(&d, &["^ | :subtree-digest", f]),
        ok(&d, &["^ | :subtree-digest", "works-turned.csv"])
    );
    assert_eq!(
        ok(&d, &["^ | :subtree-digest", "works-turned.csv"]),
        sha(&format!(
            "{n_root}\n{}\n{}\n{}\n",
            rows[2], rows[1], rows[0]
        ))
    );
    assert_eq!(
        three(&d, "/row", &[f]),
        rows.clone()
            .map(|row| [row.clone(), sha(&format!("{n_root}\n{row}\n")), row])
    );
}

/// A quantity written in two units is one value and one text: `1_km`
/// and `1000_m` alike.
#[test]
fn a_quantity_in_two_units_digests_alike() {
    let d = fixture("units");
    let (km, m) = ("way-km.json?autounits", "way-m.json?autounits");
    assert_eq!(ok(&d, &["/road | ::way", km]), "1_km");
    assert_eq!(ok(&d, &["/road | ::way", m]), "1000_m");
    let node = sha(r#"{"way":["quantity","1000","m"]}"#);
    assert_eq!(ok(&d, &["/road | :node-digest", km]), node);
    assert_eq!(ok(&d, &["/road | :node-digest", m]), node);
    assert_eq!(three(&d, "/road", &[km]), three(&d, "/road", &[m]));
    assert_eq!(three(&d, "/road/way", &[km]), three(&d, "/road/way", &[m]));
    // read as the numbers they are written as, the two are other data
    assert_eq!(
        ok(&d, &["/road | :node-digest", "way-km.json"]),
        sha(r#"{"way_km":["number","1"]}"#)
    );
    assert_eq!(
        ok(&d, &["/road | :node-digest", "way-m.json"]),
        sha(r#"{"way_m":["number","1000"]}"#)
    );
}

/// A property with no value is no field of the record: a null member
/// is no part of the node digest.
#[test]
fn a_null_member_is_no_part() {
    let d = fixture("null");
    let node = sha(r#"{"author":["text","Austen"],"title":["text","Emma"]}"#);
    assert_eq!(ok(&d, &["^ | :node-digest", "emma.json"]), node);
    assert_eq!(ok(&d, &["^ | :node-digest", "emma-null.json"]), node);
    // In this reading every member is a node, the null one too, with
    // an empty record: it is a child, and the subtree digest holds
    // its line.
    assert_eq!(
        ok(&d, &["/note | :node-digest", "emma-null.json"]),
        sha("{}")
    );
    assert_ne!(
        ok(&d, &["^ | :subtree-digest", "emma.json"]),
        ok(&d, &["^ | :subtree-digest", "emma-null.json"])
    );
    // In the property reading a scalar member is a property and no
    // node: the two files digest alike in all three.
    assert_eq!(
        three(&d, "^", &["json2:emma.json"]),
        three(&d, "^", &["json2:emma-null.json"])
    );
    assert_eq!(
        three(&d, "^", &["json2:emma.json"]),
        [[node.clone(), node.clone(), node.clone()]]
    );
}

/// The chain of a node begins at the root of its own source, "so
/// that no digest moves with the name a source is mounted under":
/// one file, mounted alone and under a name, every node's three
/// digests alike. The node above named mounts holds the sources by
/// their subtree digests, in the ascending order of the digests as
/// written, with no name.
#[test]
fn a_source_digests_alike_under_a_name_and_alone() {
    let d = fixture("mounts");
    for file in ["shelf.xml", "iliad.json"] {
        let mut alone = three(&d, "^", &[file]);
        alone.extend(three(&d, "//*", &[file]));
        for name in ["lib", "zeta"] {
            let source = format!("{name}={file}");
            let mut named = three(&d, &format!("/{name}"), &[source.as_str()]);
            named.extend(three(&d, &format!("/{name}//*"), &[source.as_str()]));
            assert_eq!(named, alone, "{source}");
        }
    }
    // beside another source too
    let mut alone = three(&d, "^", &["shelf.xml"]);
    alone.extend(three(&d, "//*", &["shelf.xml"]));
    let both = ["muses=iliad.json", "lib=shelf.xml"];
    let mut named = three(&d, "/lib", &both);
    named.extend(three(&d, "/lib//*", &both));
    assert_eq!(named, alone);
    // The node above the mounts: its record is empty, and its
    // sources' lines are their subtree digests in ascending order,
    // under no name, whatever the names and the order of mounting.
    let s_shelf = ok(&d, &["^ | :subtree-digest", "shelf.xml"]);
    let s_iliad = ok(&d, &["^ | :subtree-digest", "iliad.json"]);
    let mut sources = [s_shelf.clone(), s_iliad.clone()];
    sources.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    let above = sha(&format!("{}\n{}\n{}\n", sha("{}"), sources[0], sources[1]));
    for mounts in [
        ["lib=shelf.xml", "muses=iliad.json"],
        ["muses=iliad.json", "lib=shelf.xml"],
        ["a=iliad.json", "z=shelf.xml"],
        ["z=iliad.json", "a=shelf.xml"],
    ] {
        assert_eq!(
            ok(&d, &["^ | :node-digest", mounts[0], mounts[1]]),
            sha("{}")
        );
        assert_eq!(
            ok(&d, &["^ | :subtree-digest", mounts[0], mounts[1]]),
            above,
            "{mounts:?}"
        );
    }
    // one source under a name: one line
    assert_eq!(
        ok(&d, &["^ | :subtree-digest", "lib=shelf.xml"]),
        sha(&format!("{}\n{s_shelf}\n", sha("{}")))
    );
}

/// The three are core fields: `:fields` lists them, and the adapter's
/// rung under one of their names is refused with the pointer, as
/// under any core field's.
#[test]
fn the_three_are_core_fields() {
    let d = fixture("fields");
    let fields = ok(&d, &["^ | :fields", "line.xml"]);
    assert!(
        fields.ends_with(":elided; :node-digest; :ancestry-digest; :subtree-digest)"),
        "{fields}"
    );
    for key in ["node-digest", "ancestry-digest", "subtree-digest"] {
        let (success, out, err) = qua(&d, &[&format!("/line | :::{key}"), "line.xml"]);
        assert!(!success, "{out}");
        assert!(
            err.contains(&format!(
                "':::{key}' is the adapter metadata, and '{key}' is a core property: write \
                 ':{key}'"
            )),
            "{err}"
        );
        // as it is written: `` and 64 hexadecimal characters
        // in lower case
        let digest = ok(&d, &[&format!("/line | :{key}"), "line.xml"]);
        let hex = digest.strip_prefix("").expect(&digest);
        assert!(
            hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
            "{digest}"
        );
    }
}

/// The lines of a text stand in the text's order and bear no name:
/// `line` is the reader's word for each.
#[test]
fn the_lines_of_a_text_bear_no_name() {
    let d = fixture("lines");
    let f = "lines:proem.txt";
    let first = sha(r#"{"":["text","Sing, goddess, the wrath of Achilles"]}"#);
    let second = sha(r#"{"":["text","Peleus' son"]}"#);
    assert_eq!(lines(&d, &["/line | :name", f]), ["line", "line", "line"]);
    assert_eq!(
        lines(&d, &["/line | :node-digest", f]),
        [first.clone(), second.clone(), first.clone()]
    );
    let own = ok(&d, &["^ | :node-digest", f]);
    assert_eq!(
        ok(&d, &["^ | :subtree-digest", f]),
        nested(&own, &[first.clone(), second, first])
    );
}

/// The same data written into a database in two orders: the tables
/// created the other way round, the rows inserted the other way
/// round.
fn database(dir: &Path, name: &str, turned: bool) {
    let db = rusqlite::Connection::open(dir.join(name)).unwrap();
    let mut tables = [
        "CREATE TABLE works (id INTEGER PRIMARY KEY, title TEXT, books INTEGER);",
        // (a table that declares no key)
        "CREATE TABLE notes (line TEXT, work INTEGER);",
    ];
    let mut rows = [
        "INSERT INTO works VALUES (1, 'Iliad', 24);",
        "INSERT INTO works VALUES (2, 'Odyssey', 24);",
        "INSERT INTO works VALUES (3, 'Histories', 9);",
        "INSERT INTO notes VALUES ('the wrath', 1);",
        "INSERT INTO notes VALUES ('the return', 2);",
        "INSERT INTO notes VALUES ('the inquiry', 3);",
    ];
    if turned {
        tables.reverse();
        rows.reverse();
    }
    db.execute_batch(&tables.concat()).unwrap();
    db.execute_batch(&rows.concat()).unwrap();
}

/// A database's tables are a set under their names, a keyed table's
/// rows a set under their keys, a row's cells a set under their
/// columns' names, and the rows of a table that has no key stand by
/// their digests: the same data digests alike whatever order the
/// tables were created and the rows inserted in.
#[test]
fn a_database_digests_alike_in_any_order_of_writing() {
    let d = fixture("database");
    database(&d, "shelf.db", false);
    database(&d, "turned.db", true);
    // the table with no key lists its rows by their row ids, which
    // follow the inserts: the two files list other rows first
    assert_ne!(
        lines(&d, &["/notes/* | ::line", "shelf.db"]),
        lines(&d, &["/notes/* | ::line", "turned.db"])
    );
    for path in ["^", "/works", "/notes", "/works/*", "/works/*/*"] {
        assert_eq!(
            three(&d, path, &["shelf.db"]),
            three(&d, path, &["turned.db"]),
            "{path}"
        );
    }
    for f in ["shelf.db", "turned.db"] {
        let node = |path: &str| ok(&d, &[&format!("{path} | :node-digest"), f]);
        let subtree = |path: &str| ok(&d, &[&format!("{path} | :subtree-digest"), f]);
        // a row's cells under their columns' names, in the order of
        // the names
        let cells = children(&d, "/works/1", &[f]);
        assert_eq!(
            cells.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
            ["id", "title", "books"]
        );
        assert_eq!(
            subtree("/works/1"),
            nested(&node("/works/1"), &members(cells))
        );
        // a keyed table's rows under their keys
        let rows = children(&d, "/works", &[f]);
        assert_eq!(
            rows.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
            ["1", "2", "3"]
        );
        assert_eq!(subtree("/works"), nested(&node("/works"), &members(rows)));
        // the rows of a table with no key: by their digests, no name
        let rows = children(&d, "/notes", &[f]);
        assert_eq!(rows.len(), 3);
        assert_eq!(subtree("/notes"), nested(&node("/notes"), &unordered(rows)));
        // the tables under their names
        let tables = children(&d, "^", &[f]);
        assert_eq!(subtree("^"), nested(&node("^"), &members(tables)));
    }
    // (the names stand in the tables' line: `notes` before `works`)
    let tables: Vec<String> = members(children(&d, "^", &["shelf.db"]));
    assert!(
        tables[0].starts_with("\"notes\" ") && tables[1].starts_with("\"works\" "),
        "{tables:?}"
    );
}

/// A directory's entries are a set under their file names: two
/// directories that hold the same files, written in two orders,
/// digest alike. A file that holds a JSON object has the object's
/// members as its children, and they stand as an object's members
/// do, in the order of their names, whatever traits the file bears.
#[test]
fn a_directory_digests_alike_in_any_order_of_writing() {
    let d = fixture("directory");
    let files = [
        ("b.txt", "Sing, goddess"),
        ("a.txt", "Tell me, Muse"),
        ("sub/c.txt", "This is the showing forth"),
        ("notes.json", r#"{"keeper": "Callimachus", "hall": "east"}"#),
    ];
    for (dir, turned) in [("one", false), ("two", true)] {
        std::fs::create_dir_all(d.join(dir)).unwrap();
        let mut order: Vec<&(&str, &str)> = files.iter().collect();
        if turned {
            order.reverse();
        }
        for (name, text) in order {
            let at = d.join(dir).join(name);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, text).unwrap();
        }
    }
    assert_eq!(three(&d, "^", &["one"]), three(&d, "^", &["two"]));
    assert_eq!(three(&d, "/sub", &["one"]), three(&d, "/sub", &["two"]));
    let node = |path: &str| ok(&d, &[&format!("{path} | :node-digest"), "one"]);
    let subtree = |path: &str| ok(&d, &[&format!("{path} | :subtree-digest"), "one"]);
    // the entries under their names, in the order of the names
    let entries = children(&d, "^", &["one"]);
    assert_eq!(entries.len(), 4);
    assert_eq!(subtree("^"), nested(&node("^"), &members(entries)));
    // The object in the file, the directory's files grafted
    // (`?graft`): its members as the file wrote them, and in the
    // order of their names in the file's line. The file bears a
    // file's traits, and its children are the object's all the same.
    let grafted = "one?graft";
    let written = children(&d, "/notes.json", &[grafted]);
    assert_eq!(
        written.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
        ["keeper", "hall"]
    );
    assert_eq!(
        ok(&d, &["/notes.json | :subtree-digest", grafted]),
        nested(
            &ok(&d, &["/notes.json | :node-digest", grafted]),
            &members(written)
        )
    );
    // and the directory over the grafted files, in any order of
    // writing
    assert_eq!(three(&d, "^", &[grafted]), three(&d, "^", &["two?graft"]));
}

/// An archive's members are a set under their names, as a
/// directory's entries are: two archives that hold the same members,
/// packed in two orders, digest alike.
#[test]
fn an_archive_digests_alike_in_any_order_of_packing() {
    let d = fixture("archive");
    let members_of = [
        ("b.txt", "Sing, goddess"),
        ("a.txt", "Tell me, Muse"),
        ("epic/c.txt", "This is the showing forth"),
    ];
    for (name, turned) in [("one.tar", false), ("two.tar", true)] {
        let mut order: Vec<&(&str, &str)> = members_of.iter().collect();
        if turned {
            order.reverse();
        }
        let mut b = tar::Builder::new(Vec::new());
        for (member, text) in order {
            let mut h = tar::Header::new_gnu();
            h.set_size(text.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            b.append_data(&mut h, member, text.as_bytes()).unwrap();
        }
        std::fs::write(d.join(name), b.into_inner().unwrap()).unwrap();
    }
    assert_ne!(
        lines(&d, &["/* | :name", "one.tar"]),
        lines(&d, &["/* | :name", "two.tar"])
    );
    assert_eq!(three(&d, "^", &["one.tar"]), three(&d, "^", &["two.tar"]));
    let entries = children(&d, "^", &["one.tar"]);
    assert_eq!(
        ok(&d, &["^ | :subtree-digest", "one.tar"]),
        nested(&ok(&d, &["^ | :node-digest", "one.tar"]), &members(entries))
    );
}

/// A workbook: its sheets are a set under their names; a sheet's
/// rows stand in the sheet's order, each under its number, which is
/// the sheet's own address for it; a row's cells are a set under the
/// header's names.
#[test]
fn a_workbook_holds_sheets_by_name_and_rows_in_their_order() {
    let d = fixture("workbook");
    let f = format!("{}/tests/fixtures/ledger.xlsx", env!("CARGO_MANIFEST_DIR"));
    let f = f.as_str();
    let node = |path: &str| ok(&d, &[&format!("{path} | :node-digest"), f]);
    let subtree = |path: &str| ok(&d, &[&format!("{path} | :subtree-digest"), f]);
    // the sheets as the workbook lists them, and in the order of
    // their names in its line
    let sheets = children(&d, "^", &[f]);
    assert_eq!(
        sheets.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
        ["scrolls", "loans"]
    );
    assert_eq!(subtree("^"), nested(&node("^"), &members(sheets)));
    // the rows in the sheet's order, under their numbers
    let rows = children(&d, "/scrolls", &[f]);
    assert!(rows.len() > 2 && rows[0].0 == "2", "{rows:?}");
    assert_eq!(
        subtree("/scrolls"),
        nested(&node("/scrolls"), &elements(rows))
    );
    // a row's cells under the header's names
    let cells = children(&d, "/scrolls/2", &[f]);
    assert_eq!(
        subtree("/scrolls/2"),
        nested(&node("/scrolls/2"), &members(cells))
    );
}

/// A digest read in the body of a data-aware macro is the one read
/// in the query: `/data` is the macro's name for the dataset, as a
/// mount's name is the reader's, and a chain begins at the root of
/// the node's own source.
#[test]
fn a_digest_read_in_a_macros_body_is_the_one_read_in_the_query() {
    let d = fixture("macro");
    for (field, own) in [
        ("ancestry-digest", "/title"),
        ("node-digest", "/title"),
        ("subtree-digest", "/heroes"),
        ("ancestry-digest", "/heroes/*[1]"),
    ] {
        let in_query = ok(&d, &[&format!("{own} | :{field}"), "iliad.json"]);
        // the dataset an apex mount
        assert_eq!(
            ok(
                &d,
                &[
                    &format!("macro &m!: q(@(${{/data{own} | :{field}}})); ^ | &m!"),
                    "iliad.json"
                ]
            ),
            format!("@(\"{in_query}\")"),
            "{own} | :{field}"
        );
        // the dataset an arbor of named mounts
        assert_eq!(
            ok(
                &d,
                &[
                    &format!("macro &m!: q(@(${{/data/lib{own} | :{field}}})); ^ | &m!"),
                    "lib=iliad.json",
                    "shelf=shelf.xml"
                ]
            ),
            format!("@(\"{in_query}\")"),
            "/lib{own} | :{field}"
        );
    }
    // the dataset's root is a root in the body as in the query
    let root = ok(&d, &["^ | :ancestry-digest", "iliad.json"]);
    assert_eq!(
        ok(
            &d,
            &[
                "macro &m!: q(@(${/data | :ancestry-digest})); ^ | &m!",
                "iliad.json"
            ]
        ),
        format!("@(\"{root}\")")
    );
}
