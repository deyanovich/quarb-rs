//! The readers whose nodes `| json` wrote as arrays by the names of
//! their children alone (ruling 2026-12-22): "A node is written as
//! an array where it carries `list` and nowhere else. A table is
//! then an object keyed by its rows' names whatever the keys are.
//! The array of the rows is asked for." A relational table keyed 1
//! to n, a mailbox, a row whose columns are numbered, a directory
//! and an archive whose entries are named 1 to n were arrays and are
//! objects keyed by those names. The lists of the JSON data model
//! carry `list` and stay arrays, and its keyed containers stay
//! objects, empty or not.

use std::io::Write;
use std::path::{Path, PathBuf};

fn run(dir: &Path, args: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout)
            .unwrap()
            .trim_end()
            .to_string(),
        String::from_utf8(out.stderr)
            .unwrap()
            .trim_end()
            .to_string(),
    )
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let (success, out, err) = run(dir, args);
    assert!(success, "qua {args:?}: {err}");
    out
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("qua-node-form-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The scrolls of a library: a table keyed 1, 2, 3, the same with a
/// row gone (1, 2, 4), one with no rows and one keyed by its titles.
fn library(tag: &str) -> PathBuf {
    let dir = scratch(tag);
    let db = rusqlite::Connection::open(dir.join("scrolls.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE scrolls (id integer primary key, title text);
         INSERT INTO scrolls VALUES (1,'Iliad'),(2,'Odyssey'),(3,'Theogony');
         CREATE TABLE gaps (id integer primary key, title text);
         INSERT INTO gaps VALUES (1,'Iliad'),(2,'Odyssey'),(4,'Theogony');
         CREATE TABLE none (id integer primary key, title text);
         CREATE TABLE named (title text primary key, books integer) WITHOUT ROWID;
         INSERT INTO named VALUES ('Iliad', 24), ('Odyssey', 24);",
    )
    .unwrap();
    dir
}

/// A table keyed 1, 2, 3 was the array of its rows,
/// `[{"id": 1, "title": "Iliad"}, …]`, where the table keyed 1, 2, 4
/// was an object: a deleted row changed the form of the answer. Both
/// are objects keyed by their rows' names.
#[test]
fn a_table_is_an_object_keyed_by_its_rows_names() {
    let d = library("table");
    assert_eq!(
        ok(&d, &["/scrolls | json", "scrolls.db"]),
        r#"{"1": {"id": 1, "title": "Iliad"}, "2": {"id": 2, "title": "Odyssey"}, "3": {"id": 3, "title": "Theogony"}}"#
    );
    assert_eq!(
        ok(&d, &["/gaps | json", "scrolls.db"]),
        r#"{"1": {"id": 1, "title": "Iliad"}, "2": {"id": 2, "title": "Odyssey"}, "4": {"id": 4, "title": "Theogony"}}"#
    );
    assert_eq!(
        ok(&d, &["/named | json", "scrolls.db"]),
        r#"{"Iliad": {"title": "Iliad", "books": 24}, "Odyssey": {"title": "Odyssey", "books": 24}}"#
    );
    // a table with no rows is a node of a kind that holds nothing:
    // its own value, as it was
    assert_eq!(ok(&d, &["/none | json", "scrolls.db"]), "null");
    // the database, each table in its form
    assert_eq!(
        ok(&d, &["^ | json", "scrolls.db"]),
        concat!(
            r#"{"gaps": {"1": {"id": 1, "title": "Iliad"}, "2": {"id": 2, "title": "Odyssey"}, "4": {"id": 4, "title": "Theogony"}}, "#,
            r#""named": {"Iliad": {"title": "Iliad", "books": 24}, "Odyssey": {"title": "Odyssey", "books": 24}}, "#,
            r#""none": null, "#,
            r#""scrolls": {"1": {"id": 1, "title": "Iliad"}, "2": {"id": 2, "title": "Odyssey"}, "3": {"id": 3, "title": "Theogony"}}}"#
        )
    );
}

/// A table with no key names its rows by their row ids, one to the
/// count until a row is deleted: it was an array until then
/// (`"plain": [{"title": "Iliad", "books": 24}, …]`) and an object
/// after, and is an object both times.
#[test]
fn a_table_with_no_key_is_an_object_keyed_by_its_row_ids() {
    let d = scratch("keyless");
    let db = rusqlite::Connection::open(d.join("plain.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE plain (title text, books integer);
         INSERT INTO plain VALUES ('Iliad', 24), ('Odyssey', 24);
         CREATE TABLE gone (title text, books integer);
         INSERT INTO gone VALUES ('Iliad', 24), ('Odyssey', 24), ('Aeneid', 12);
         DELETE FROM gone WHERE title = 'Odyssey';",
    )
    .unwrap();
    drop(db);
    assert_eq!(
        ok(&d, &["^ | json", "plain.db"]),
        concat!(
            r#"{"gone": {"1": {"title": "Iliad", "books": 24}, "3": {"title": "Aeneid", "books": 12}}, "#,
            r#""plain": {"1": {"title": "Iliad", "books": 24}, "2": {"title": "Odyssey", "books": 24}}}"#
        )
    );
}

/// The array of a table's rows is the rows asked for, and a row is
/// the object of its cells, as they were.
#[test]
fn the_array_of_the_rows_is_asked_for() {
    let d = library("rows");
    assert_eq!(
        ok(&d, &["/scrolls/* | % @| json", "scrolls.db"]),
        r#"[{"id": 1, "title": "Iliad"}, {"id": 2, "title": "Odyssey"}, {"id": 3, "title": "Theogony"}]"#
    );
    assert_eq!(
        ok(&d, &["/scrolls/* | json", "scrolls.db"]),
        "{\"id\": 1, \"title\": \"Iliad\"}\n{\"id\": 2, \"title\": \"Odyssey\"}\n{\"id\": 3, \"title\": \"Theogony\"}"
    );
    assert_eq!(
        ok(&d, &["/scrolls/* @| #", "scrolls.db"]),
        "#(@(id; title);\n  %(1; \"Iliad\");\n  %(2; \"Odyssey\");\n  %(3; \"Theogony\"))"
    );
}

/// `| kaiv` writes the value `| json` writes: the table was a list
/// there (`/@results/0/@value/0::id=1`) and is a record keyed by its
/// rows' names.
#[test]
fn kaiv_writes_the_table_as_json_does() {
    let d = library("kaiv");
    assert_eq!(
        ok(&d, &["/scrolls | kaiv", "scrolls.db"]),
        ".!kaiv\n\n\
         !int\n/@results/0/1::id=1\n/@results/0/1::title=Iliad\n\
         !int\n/@results/0/2::id=2\n/@results/0/2::title=Odyssey\n\
         !int\n/@results/0/3::id=3\n/@results/0/3::title=Theogony"
    );
}

/// The other readers that name children by number and say no `list`:
/// a mailbox names its messages by their ordinals, a row may have
/// columns named 1 and 2, a directory and an archive may hold entries
/// named so. Each was an array (`["Sing, goddess.\n", "Arms and the
/// man."]` for the mailbox) and is an object keyed by the names.
#[test]
fn the_other_readers_are_objects_keyed_by_their_childrens_names() {
    let d = scratch("readers");
    std::fs::create_dir_all(d.join("numbered")).unwrap();
    let write = |name: &str, text: &str| std::fs::write(d.join(name), text).unwrap();
    write(
        "box.mbox",
        "From homer@example.org Thu Jan  1 00:00:00 1970\n\
         From: homer@example.org\nSubject: Iliad\nMessage-ID: <1@example.org>\n\n\
         Sing, goddess.\n\n\
         From virgil@example.org Thu Jan  1 00:00:00 1970\n\
         From: virgil@example.org\nSubject: Aeneid\nMessage-ID: <2@example.org>\n\n\
         Arms and the man.\n",
    );
    write("num.csv", "1,2\nIliad,-750\nAeneid,-19\n");
    write("numbered/1", "Iliad\n");
    write("numbered/2", "Odyssey\n");
    {
        let mut z = zip::ZipWriter::new(std::fs::File::create(d.join("pack.zip")).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("1", o).unwrap();
        z.write_all(b"Iliad\n").unwrap();
        z.start_file("2", o).unwrap();
        z.write_all(b"Odyssey\n").unwrap();
        z.finish().unwrap();
    }
    assert_eq!(
        ok(&d, &["^ | json", "mail:box.mbox"]),
        r#"{"1": "Sing, goddess.\n", "2": "Arms and the man."}"#
    );
    // the array of the messages is asked for
    assert_eq!(
        ok(&d, &["/*:: @| json", "mail:box.mbox"]),
        r#"["Sing, goddess.\n", "Arms and the man."]"#
    );
    assert_eq!(
        ok(&d, &["/* | json", "num.csv"]),
        "{\"1\": \"Iliad\", \"2\": \"-750\"}\n{\"1\": \"Aeneid\", \"2\": \"-19\"}"
    );
    assert_eq!(
        ok(&d, &["^ | json", "numbered"]),
        r#"{"1": "Iliad\n", "2": "Odyssey\n"}"#
    );
    assert_eq!(
        ok(&d, &["^ | json", "pack.zip"]),
        r#"{"1": "Iliad\n", "2": "Odyssey\n"}"#
    );
}

/// A PDF from numbered object bodies (1-based, contiguous), with its
/// xref table and trailer.
fn pdf(objects: &[&str]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", i + 1).into_bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n", objects.len() + 1).into_bytes());
    out.extend(b"0000000000 65535 f \n");
    for off in offsets {
        out.extend(format!("{off:010} 00000 n \n").into_bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF",
            objects.len() + 1
        )
        .into_bytes(),
    );
    out
}

/// A list is an array whatever its items are named. An array of a
/// PDF's object graph carries `list` and names every item `item`: it
/// was an object with the one key repeated,
/// `{"item": 0, "item": 0, "item": 612, "item": 792}`, which `| kaiv`
/// refused and `@| #` read as one column holding the last item.
#[test]
fn a_list_whose_items_share_a_name_is_an_array() {
    let d = scratch("pdf");
    std::fs::write(
        d.join("iliad.pdf"),
        pdf(&[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Boxes [[1 2] << /A 1 >>] /Empty [] /Resources << >> >>",
        ]),
    )
    .unwrap();
    assert_eq!(
        ok(&d, &["/objects/page/MediaBox | json", "iliad.pdf"]),
        "[0, 0, 612, 792]"
    );
    assert_eq!(ok(&d, &["/objects/page/Empty | json", "iliad.pdf"]), "[]");
    assert_eq!(
        ok(&d, &["/objects/page/MediaBox | kaiv", "iliad.pdf"]),
        ".!kaiv\n\n!int\n/@results/0/@value+=0\n!int\n/@results/0/@value+=0\n\
         !int\n/@results/0/@value+=612\n!int\n/@results/0/@value+=792"
    );
    assert_eq!(
        ok(&d, &["/objects/page/MediaBox @| #", "iliad.pdf"]),
        "#(@(0; 0; 612; 792))"
    );
}

/// The lists of the JSON data model carry `list` and are arrays as
/// they were, in JSON, YAML, TOML and CBOR alike, the empty one
/// `[]`; a keyed container stays an object, one keyed 1, 2 among
/// them, the empty one `{}`.
#[test]
fn the_json_data_model_does_not_move() {
    let twins = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/twins/adapters_fixtures");
    for format in ["json", "yaml", "toml", "cbor"] {
        let f = format!("library.{format}");
        assert_eq!(
            ok(&twins, &["/shelves/1/scrolls | json", &f]),
            r#"["Iliad", "Odyssey"]"#,
            "{format}"
        );
        assert_eq!(
            ok(&twins, &["/shelves/3/scrolls | json", &f]),
            "[]",
            "{format}"
        );
        assert_eq!(
            ok(&twins, &["/keeper | json", &f]),
            r#"{"name": "Callimachus", "since": -260}"#,
            "{format}"
        );
        assert_eq!(
            ok(&twins, &["/shelves/1 | json", &f]),
            r#"{"id": 1, "subject": "epic", "scrolls": ["Iliad", "Odyssey"]}"#,
            "{format}"
        );
    }
    let d = scratch("model");
    let write = |name: &str, text: &str| std::fs::write(d.join(name), text).unwrap();
    write(
        "shelf.json",
        r#"{"shelf": [{"t": "Iliad"}, {"t": "Aeneid"}], "byid": {"1": "Homer", "2": "Hesiod"}, "e": {}, "f": [], "mixed": [1, {"x": 2}, 3], "n": null}"#,
    );
    write("s.jsonl", "{\"t\": \"Iliad\"}\n{\"t\": \"Aeneid\"}\n");
    write("docs.yaml", "kind: A\n---\nkind: B\n");
    write(
        "s.toml",
        "e = {}\nf = []\n[byid]\n1 = \"Homer\"\n2 = \"Hesiod\"\n[[rows]]\nt = \"Iliad\"\n[[rows]]\nt = \"Aeneid\"\n",
    );
    let whole = r#"{"shelf": [{"t": "Iliad"}, {"t": "Aeneid"}], "byid": {"1": "Homer", "2": "Hesiod"}, "e": {}, "f": [], "mixed": [1, {"x": 2}, 3], "n": null}"#;
    assert_eq!(ok(&d, &["^ | json", "shelf.json"]), whole);
    // the property reading keeps a list's scalars off the tree, and
    // the list comes back in the order of its places
    assert_eq!(
        ok(&d, &["/mixed | json", "json2:shelf.json"]),
        r#"[1, {"x": 2}, 3]"#
    );
    assert_eq!(
        ok(&d, &["/byid | json", "json2:shelf.json"]),
        r#"{"1": "Homer", "2": "Hesiod"}"#
    );
    // the lines of a JSON Lines file and the documents of a YAML file
    assert_eq!(
        ok(&d, &["^ | json", "s.jsonl"]),
        r#"[{"t": "Iliad"}, {"t": "Aeneid"}]"#
    );
    assert_eq!(
        ok(&d, &["^ | json", "docs.yaml"]),
        r#"[{"kind": "A"}, {"kind": "B"}]"#
    );
    assert_eq!(
        ok(&d, &["^ | json", "s.toml"]),
        r#"{"e": {}, "f": [], "byid": {"1": "Homer", "2": "Hesiod"}, "rows": [{"t": "Iliad"}, {"t": "Aeneid"}]}"#
    );
}
