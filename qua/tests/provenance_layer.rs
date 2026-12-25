//! The provenance layer of a run (spec: The Provenance Layer; the
//! user's rulings of 2026-12-05, D26 to D29, AS109, AS111, AS116):
//! where a host asks for it, evaluating a query yields, beside its
//! answer and its diagnostics, for each scalar of each result the
//! list of the entries of that scalar's provenance, in the shape of
//! the answer, and once for the run the table of mounts. The asking
//! changes nothing in the answer.
//!
//! The reference tool is asked with `--prov`. It prints under each
//! result a line for each of its fields with where the field was
//! read, and with `--json` hands a program one document of four
//! members: `results`, `provenance`, `mounts` and `diagnostics`.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-layer-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lib.csv"),
        "title,genre,pages\nThe Iliad,epic,560\nThe Odyssey,epic,430\nCandide,novel,130\n",
    )
    .unwrap();
    let db = rusqlite::Connection::open(dir.join("lib.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE authors (id INTEGER PRIMARY KEY, name TEXT);
         CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT, year INTEGER,
                             author_id INTEGER REFERENCES authors(id));
         CREATE TABLE notes (body TEXT, g TEXT);
         INSERT INTO authors VALUES (1, 'Homer'), (2, 'Voltaire');
         INSERT INTO books VALUES (1, 'The Iliad', -750, 1), (2, 'Candide', 1759, 2),
                                  (3, 'The Odyssey', -725, 1);
         INSERT INTO notes VALUES ('first', 'b'), ('second', 'a'), ('third', 'b'), ('fourth', 'a');",
    )
    .unwrap();
    dir
}

/// Standard output, and standard error, of a run that succeeds.
fn qua(dir: &Path, args: &[&str]) -> (String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env_remove("QUARB_TRACK")
        .current_dir(dir)
        .arg("--reproducible")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{args:?}: {err}");
    (
        String::from_utf8_lossy(&out.stdout).trim_end().to_string(),
        err,
    )
}

/// The ancestry digest of the node at `path`, by the node's own key:
/// what its entry bears after `**`, and its record holds as
/// `ancestry-digest`, where the run asks for it (spec: Digests).
fn ancestry(dir: &Path, path: &str, source: &str) -> String {
    let digest = plain(dir, &[&format!("{path} | :ancestry-digest"), source]);
    assert_eq!(digest.len(), 64, "{path}: {digest}");
    digest
}

fn plain(dir: &Path, args: &[&str]) -> String {
    let (out, err) = qua(dir, args);
    assert_eq!(err, "", "{args:?}");
    out
}

/// Under each result a line for each of its fields, with where the
/// field was read: the locator, the property, and the identifier the
/// source gives the row. A field computed from nothing read has its
/// name and nothing after it.
#[test]
fn a_line_a_field_under_each_result() {
    let d = fixture("lines");
    assert_eq!(
        plain(
            &d,
            &[
                "--prov",
                "/lib/books/*[::year > 0] | %(t = ::title; a = ::author_id-->::name; n = 1)",
                "lib=lib.db"
            ]
        ),
        "%(t = \"Candide\"; a = \"Voltaire\"; n = 1)\n\
         \x20   t  lib:/books/2::title#books/2\n\
         \x20   a  lib:/authors/2::name#authors/2\n\
         \x20   n"
    );
    // a scalar result has one line, and a node its own
    assert_eq!(
        plain(&d, &["--prov", "/row[..2]::title", "lib.csv"]),
        "The Iliad\n    lib:/row[1]::title\n\
         The Odyssey\n    lib:/row[2]::title"
    );
    assert_eq!(
        plain(&d, &["--prov", "/row[2]", "lib.csv"]),
        "/row[2]\n    lib:/row[2]"
    );
    // an aggregate: every origin while they are few
    assert_eq!(
        plain(&d, &["--prov", "/row::pages @| sum", "lib.csv"]),
        "1120\n    lib:/row[1]::pages;\
         lib:/row[2]::pages;\
         lib:/row[3]::pages"
    );
    // nested: a field of a record in a record, an item of a list
    assert_eq!(
        plain(
            &d,
            &[
                "--prov",
                "/row[1] | %(b = %(t = ::title; p = ::pages); gs = @(::genre; \"x\"))",
                "lib.csv"
            ]
        ),
        "%(b = %(t = \"The Iliad\"; p = \"560\"); gs = @(\"epic\"; \"x\"))\n\
         \x20   b:t    lib:/row[1]::title\n\
         \x20   b:p    lib:/row[1]::pages\n\
         \x20   gs[1]  lib:/row[1]::genre\n\
         \x20   gs[2]"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The asking changes nothing in the answer.
#[test]
fn the_answer_is_the_same_with_the_layer_and_without() {
    let d = fixture("same");
    for query in [
        "/row::title",
        "/row | %(t = ::title; p = ::pages)",
        "/row @|{.::genre} %($.genre; n = count)",
        "/row::pages @| sum",
    ] {
        let without = plain(&d, &[query, "lib.csv"]);
        let with: Vec<String> = plain(&d, &["--prov", query, "lib.csv"])
            .lines()
            .filter(|l| !l.starts_with("    "))
            .map(str::to_string)
            .collect();
        assert_eq!(with.join("\n"), without, "{query}");
        // and with --json the answer is the document's `results`
        let json = plain(&d, &["--json", query, "lib.csv"]);
        let doc = plain(&d, &["--prov", "--json", query, "lib.csv"]);
        assert!(
            doc.starts_with(&format!("{{\"results\": {json}, \"provenance\": [")),
            "{query}: {doc}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// One document of four members for a program: the answer as
/// `--json` prints it, the lists of entries in the answer's shape,
/// the table of mounts, the diagnostics.
#[test]
fn one_document_of_four_members() {
    let d = fixture("document");
    let entry = |path: &str, field: &str, dpid: &str, digest: &str| {
        format!(
            "{{\"source\": \"lib\", \"path\": \"{path}\", \"field\": \"{field}\", \
             \"instant\": null, \"instant-from\": null, \"dpid\": \"{dpid}\", \
             \"node-digest\": null, \"ancestry-digest\": {digest}, \
             \"subtree-digest\": null, \"claim\": null, \
             \"count\": null, \"at-most\": null, \"query\": null}}"
        )
    };
    // (no digest in an entry of a run that asks for none)
    assert_eq!(
        plain(
            &d,
            &[
                "--prov",
                "--json",
                "/lib/books/2 | %(t = ::title; a = ::author_id-->::name; n = 1)",
                "lib=lib.db"
            ]
        ),
        format!(
            "{{\"results\": [{{\"t\": \"Candide\", \"a\": \"Voltaire\", \"n\": 1}}], \
             \"provenance\": [{{\"t\": [{}], \"a\": [{}], \"n\": []}}], \
             \"mounts\": {{\"lib\": \"lib.db\"}}, \"diagnostics\": []}}",
            entry("/books/2", "title", "books/2", "null"),
            entry("/authors/2", "name", "authors/2", "null"),
        )
    );
    // and the one that its switch asks for, in each
    let of = |path: &str| format!("\"{}\"", ancestry(&d, path, "lib=lib.db"));
    assert_eq!(
        plain(
            &d,
            &[
                "--prov",
                "--ancestry-digest",
                "--json",
                "/lib/books/2 | %(t = ::title; a = ::author_id-->::name; n = 1)",
                "lib=lib.db"
            ]
        ),
        format!(
            "{{\"results\": [{{\"t\": \"Candide\", \"a\": \"Voltaire\", \"n\": 1}}], \
             \"provenance\": [{{\"t\": [{}], \"a\": [{}], \"n\": []}}], \
             \"mounts\": {{\"lib\": \"lib.db\"}}, \"diagnostics\": []}}",
            entry("/books/2", "title", "books/2", &of("/lib/books/2")),
            entry("/authors/2", "name", "authors/2", &of("/lib/authors/2")),
        )
    );
    // a source mounted alone stands in the table under the name its
    // provenance writes, and a warning of the run is in the document
    // as on standard error
    let (doc, err) = qua(
        &d,
        &[
            "--prov",
            "--json",
            "/row[1] | %(t = ::title) | :nope",
            "lib.csv",
        ],
    );
    assert!(doc.contains("\"mounts\": {\"lib\": \"lib.csv\"}"), "{doc}");
    assert!(
        doc.contains("\"diagnostics\": [{\"severity\": \"warning\", \"code\": \"UNKNOWN_FIELD\""),
        "{doc}"
    );
    assert!(err.starts_with("warning UNKNOWN_FIELD"), "{err}");
    let _ = std::fs::remove_dir_all(&d);
}

/// A table whose cells were each read has a list for each cell, and
/// its rows are the document's results as `--json` prints them.
#[test]
fn a_table_of_rows_in_the_document() {
    let d = fixture("table");
    let doc = plain(&d, &["--prov", "--json", "/row[..2] @| #", "lib.csv"]);
    assert!(
        doc.starts_with(
            "{\"results\": [{\"title\": \"The Iliad\", \"genre\": \"epic\", \"pages\": 560}, \
             {\"title\": \"The Odyssey\", \"genre\": \"epic\", \"pages\": 430}], \
             \"provenance\": [{\"title\": [{\"source\": \"lib\", \"path\": \"/row[1]\", \
             \"field\": \"title\","
        ),
        "{doc}"
    );
    assert!(
        doc.contains("\"path\": \"/row[2]\", \"field\": \"pages\""),
        "{doc}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A table that a command computed as a whole has one list, the
/// table's (the user's ruling AS111), and every cell of it answers
/// that list: which cell came from where is not known (AS129). At a
/// terminal the list is printed once, under the table. In the
/// document, which stands in the answer's shape, a row is an object
/// with the table's list under each of its fields, so `.target` of a
/// row reads its provenance as it reads the datum. A cell read back
/// in a query answers the same list.
#[test]
fn a_table_computed_whole_answers_its_list_at_every_cell() {
    let d = fixture("whole");
    let query = "/lib/*[:name != \"notes\"]/*[..2] @| edges(->*)";
    let printed = plain(&d, &["--prov", query, "lib=lib.db"]);
    let under: Vec<&str> = printed.lines().filter(|l| l.starts_with("    ")).collect();
    assert_eq!(
        under,
        ["    lib:/authors/1#authors/1;\
          lib:/authors/2#authors/2;\
          lib:/books/1#books/1;\
          lib:/books/2#books/2"],
        "{printed}"
    );
    assert!(
        printed.ends_with(under[0]),
        "the list stands under the table: {printed}"
    );
    let entry = |table: &str, key: u8| {
        let digest = ancestry(&d, &format!("/lib/{table}/{key}"), "lib=lib.db");
        format!(
            "{{\"source\": \"lib\", \"path\": \"/{table}/{key}\", \"field\": null, \
             \"instant\": null, \"instant-from\": null, \"dpid\": \"{table}/{key}\", \
             \"node-digest\": null, \"ancestry-digest\": \"{digest}\", \
             \"subtree-digest\": null, \
             \"claim\": null, \"count\": null, \"at-most\": null, \"query\": null}}"
        )
    };
    let list = format!(
        "[{}, {}, {}, {}]",
        entry("authors", 1),
        entry("authors", 2),
        entry("books", 1),
        entry("books", 2)
    );
    let row = format!(
        "{{\"source\": {list}, \"target\": {list}, \"label\": {list}, \"directed\": {list}}}"
    );
    let doc = plain(
        &d,
        &["--prov", "--ancestry-digest", "--json", query, "lib=lib.db"],
    );
    assert!(
        doc.contains(&format!("\"provenance\": [{row}, {row}], \"mounts\"")),
        "{doc}"
    );
    assert!(
        doc.contains("\"label\": \"author\", \"directed\": true}], \"provenance\""),
        "{doc}"
    );
    // what a cell read back answers
    assert_eq!(
        plain(
            &d,
            &[
                &format!("{query} | $_[2]:target | :%provenance:text"),
                "lib=lib.db"
            ]
        ),
        "?lib:/authors/1#authors/1;\
         lib:/authors/2#authors/2;\
         lib:/books/1#books/1;\
         lib:/books/2#books/2"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// An item of a list that a command ordered or cut answers its own
/// entry at its new place (the user's ruling of 2026-12-16, AS115
/// (b); under AS115 (a) a reversed list had one list of origins, and
/// the document had it at each item). A list that a draw computed as
/// a whole, `shuffle` and `sample`, still answers the list's entries
/// at each item (AS129).
#[test]
fn an_item_of_a_reordered_list_answers_its_own_entry() {
    let d = fixture("items");
    let entry = |row: u8| {
        format!(
            "{{\"source\": \"lib\", \"path\": \"/row[{row}]\", \"field\": \"pages\", \
             \"instant\": null, \"instant-from\": null, \"dpid\": null, \
             \"node-digest\": null, \"ancestry-digest\": null, \
             \"subtree-digest\": null, \"claim\": null, \
             \"count\": null, \"at-most\": null, \"query\": null}}"
        )
    };
    let doc = plain(
        &d,
        &["--prov", "--json", "/row::pages @| @ | reverse", "lib.csv"],
    );
    assert!(
        doc.contains(&format!(
            "\"results\": [[\"130\", \"430\", \"560\"]], \"provenance\": [[[{}], [{}], [{}]]], \
             \"mounts\"",
            entry(3),
            entry(2),
            entry(1)
        )),
        "{doc}"
    );
    let list = format!("[{}, {}, {}]", entry(1), entry(2), entry(3));
    let doc = plain(
        &d,
        &[
            "--prov",
            "--json",
            "/row::pages @| @ | shuffle(--seed=3)",
            "lib.csv",
        ],
    );
    assert!(
        doc.contains(&format!(
            "\"provenance\": [[{list}, {list}, {list}]], \"mounts\""
        )),
        "{doc}"
    );
    // a gathered list that no command reordered keeps a part an item
    let doc = plain(&d, &["--prov", "--json", "/row::pages @| @", "lib.csv"]);
    assert!(
        doc.contains(&format!(
            "\"provenance\": [[[{}], [{}], [{}]]], \"mounts\"",
            entry(1),
            entry(2),
            entry(3)
        )),
        "{doc}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A thread that still stands on a node among the values, the branch
/// of a union with no projector, answers the node where provenance is
/// asked, as on the plain door. Until 0.78 it answered null there, so
/// the asking changed the answer: two nulls and a name for two nodes
/// and a name. Each such node has its own entry under it.
#[test]
fn a_node_among_the_values_is_a_node_under_the_layer() {
    let d = fixture("union");
    let query = "/lib/books/*[..2] || /lib/authors/1::name";
    assert_eq!(
        plain(&d, &[query, "lib=lib.db"]),
        "/lib/books/1\n/lib/books/2\nHomer"
    );
    assert_eq!(
        plain(&d, &["--prov", query, "lib=lib.db"]),
        "/lib/books/1\n    lib:/books/1#books/1\n\
         /lib/books/2\n    lib:/books/2#books/2\n\
         Homer\n    lib:/authors/1::name#authors/1"
    );
    // and in the document: the node as its locator, its own entry
    let doc = plain(&d, &["--prov", "--json", query, "lib=lib.db"]);
    assert!(
        doc.starts_with("{\"results\": [\"/lib/books/1\", \"/lib/books/2\", \"Homer\"], "),
        "{doc}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The layer has no form beside the outputs that are no document of
/// their own.
#[test]
fn the_layer_is_refused_beside_csv_and_json_lines() {
    let d = fixture("refused");
    for form in ["--csv", "--jsonl", "--pretty"] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
            .current_dir(&d)
            .args(["--prov", form, "/row", "lib.csv"])
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert!(!out.status.success(), "{form}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("--prov shows the provenance layer under each result"),
            "{form}: {err}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// Where provenance is asked the store still filters (the user's
/// ruling D17; AS116 (a)): the rows that hold come back as nodes,
/// each with the place the scan gives it, a row of a table with no
/// declared key included, so the layer and the export are the scan's.
#[test]
fn the_stores_filter_stays_on_where_provenance_is_asked() {
    let d = fixture("filter");
    let query = "/notes/*[::g = \"a\"] | %(b = ::body)";
    let (with, told) = qua(&d, &["--prov", "--diagnostics=info", query, "lib.db"]);
    assert!(told.contains("PUSHED (prefilter)"), "{told}");
    // (and the line before it says what is not pushed: the whole
    // query; it said "nothing is pushed … scanning")
    assert!(
        told.contains("OPTION_NOT_PUSHED (query): the query is not pushed whole under --prov"),
        "{told}"
    );
    assert!(!told.contains("nothing is pushed"), "{told}");
    // (one space between its words: a string continued over a source
    // line printed eighteen)
    assert!(
        told.contains(
            "its rows would have no node behind them. A filter of the store may still be pushed"
        ),
        "{told}"
    );
    assert_eq!(
        with,
        "%(b = \"second\")\n    b  lib:/notes/2::body\n\
         %(b = \"fourth\")\n    b  lib:/notes/4::body"
    );
    assert_eq!(
        with,
        plain(&d, &["--prov", "--no-pushdown", query, "lib.db"])
    );
    // the export too, where the prefilter was off until 0.78
    let (kaiv, told) = qua(&d, &["--kaiv", "--diagnostics=info", query, "lib.db"]);
    assert!(told.contains("PUSHED (prefilter)"), "{told}");
    assert_eq!(
        kaiv,
        plain(&d, &["--kaiv", "--no-pushdown", query, "lib.db"])
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A count that closes a query names what it counted (spec:
/// Provenance of a Value, "an aggregate takes the union of its
/// inputs'" and "the count is always kept, so no source of a value
/// goes unnamed"). A count over a plain path is made as the walk
/// goes, or by the store itself, with no thread for a node; under
/// the layer it answered no origin, `/t/row @| count` 891 from
/// nowhere, where a count the engine collects for, `/t/row[..9] @|
/// count`, named its nine (lang's finding of 2026-12-07). The answer
/// is the same with the layer and without.
#[test]
fn a_closing_count_names_what_it_counted() {
    let d = fixture("count");
    // a file: the walk's count, and the count of what a test kept
    let whole = "3\n    lib:/row[1];\
                 lib:/row[2];\
                 lib:/row[3]";
    assert_eq!(plain(&d, &["--prov", "/row @| count", "lib.csv"]), whole);
    assert_eq!(
        plain(&d, &["--prov", "/row[..3] @| count", "lib.csv"]),
        whole
    );
    assert_eq!(
        plain(&d, &["--prov", "/row[::pages > 200] @| count", "lib.csv"]),
        "2\n    lib:/row[1];\
         lib:/row[2]"
    );
    assert_eq!(
        plain(&d, &["--prov", "/row::title @| count", "lib.csv"]),
        "3\n    lib:/row[1]::title;\
         lib:/row[2]::title;\
         lib:/row[3]::title"
    );
    // a store that counts by itself where nothing is asked of it
    assert_eq!(plain(&d, &["/lib/books/* @| count", "lib=lib.db"]), "3");
    assert_eq!(
        plain(&d, &["--prov", "/lib/books/* @| count", "lib=lib.db"]),
        "3\n    lib:/books/1#books/1;\
         lib:/books/2#books/2;\
         lib:/books/3#books/3"
    );
    assert_eq!(
        plain(
            &d,
            &["--prov", "/lib/books/*[::year < 0] @| count", "lib=lib.db"]
        ),
        "2\n    lib:/books/1#books/1;\
         lib:/books/3#books/3"
    );
    // past the bound the sources are counted
    assert_eq!(
        plain(
            &d,
            &[
                "--prov",
                "--origins",
                "2",
                "/lib/row @| count",
                "lib=lib.csv"
            ]
        ),
        "3\n    lib:/row×3"
    );
    let _ = std::fs::remove_dir_all(&d);
}
