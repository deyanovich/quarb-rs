//! The digests in a provenance (spec: Digests, Data Provenance, The
//! Provenance Layer; the user's rulings of 2026-12-23). An entry of
//! a provenance bears a digest of the node it names where the run
//! asks for it, each of the three by a switch of its own: "--prov
//! writes no digest; we should have separate --ancestor-digest,
//! --node-digest, and --subtree-digest". The node digest stands
//! after `*`, the ancestry digest after `**` and the subtree digest
//! after `***`, in that order, after the instant and the identifier,
//! each as its 64 hexadecimal characters with no word before them:
//! in what `:provenance` answers, in what `--prov` prints and in
//! what the layer holds. The record form of an entry names the three
//! after `dpid`, each null where no switch asked for it. A digest's
//! switch with no `--prov` asks for a provenance layer of digests,
//! an entry its instant and its digests and no place: "whether it's
//! digest-only or not, it goes in the same layer". The place is the
//! source's name, a colon and the path under the source, and a
//! source mounted alone is named as it would be beside others.
//!
//! The file of the table of mounts that stands beside a layer
//! written apart always holds the file digest of each source that is
//! a file, and of the model, then that of the provenance layer's own file
//! (`provenance-digest`) and of the saved result's
//! (`result-digest`), and under `--tree-digest` the subtree digest
//! of each source's root: "the full digest gets --tree-digest". A
//! line of the export bears the digests that its switches ask for. A
//! run that asks for no provenance and no digest has no layer.
//!
//! The digests are hashed here by the formulas of the specification,
//! from the records' texts written out, with the engine's `sha256`,
//! which shares no code with the digests' own hasher.
//!
//! Until 0.80 an entry bore no digest and the file held none.
//! Through the working pins of 0.80 every entry bore the ancestry
//! digest, after `##sha256:`, and `--tree-digest` was written
//! `--subtree-digest`.

use std::path::{Path, PathBuf};

/// The specification's own example of a record.
const LINE: &str = r#"<line amount="100">widget</line>"#;
const WORKS: &str = "title,author,books\nIliad,Homer,24\nOdyssey,Homer,24\nHistories,Herodotus,9\n";
const SHELF: &str = r#"{"place": "Alexandria", "works": [{"title": "Iliad", "books": 24}, {"title": "Histories", "books": 9}]}"#;
const MODEL: &str = "def &works: /works/*;\n";

/// When the fixture's files were last modified, as an instant prints.
const AT: &str = "2001-09-09T01:46:40Z";

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-digest-prov-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("line.xml"), LINE).unwrap();
    std::fs::write(dir.join("works.csv"), WORKS).unwrap();
    std::fs::write(dir.join("shelf.json"), SHELF).unwrap();
    std::fs::write(dir.join("lib.model"), MODEL).unwrap();
    std::fs::create_dir_all(dir.join("texts")).unwrap();
    std::fs::write(dir.join("texts").join("proem.txt"), "Sing, goddess\n").unwrap();
    let db = rusqlite::Connection::open(dir.join("lib.db")).unwrap();
    db.execute_batch(
        "create table books (id integer primary key, title text, year integer);
         insert into books values (1, 'Iliad', -750);
         insert into books values (2, 'Histories', -430);",
    )
    .unwrap();
    drop(db);
    // one fixed moment, so that an instant in an entry is the same
    // in every run
    let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    for name in ["line.xml", "works.csv", "shelf.json", "lib.db"] {
        std::fs::File::options()
            .write(true)
            .open(dir.join(name))
            .unwrap()
            .set_modified(at)
            .unwrap();
    }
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

/// What a run that is refused says, with nothing printed.
fn refused(dir: &Path, args: &[&str]) -> String {
    let (out, err, good) = qua(dir, args);
    assert!(!good, "{args:?}: {out}");
    assert_eq!(out, "", "{args:?}");
    err
}

/// The results of a run that prints a provenance layer under each:
/// the layer's lines, which stand indented, left out. A digest's
/// switch asks for a layer of digests, so a run that reads a
/// provenance string under such a switch prints both.
fn results(out: &str) -> String {
    out.lines()
        .filter(|line| !line.starts_with("    "))
        .collect::<Vec<_>>()
        .join("\n")
}

fn text(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// A digest as it is written, of a text hashed here.
fn sha(text: &str) -> String {
    quarb::sha256_hex(text.as_bytes())
}

/// The file digest of a file of the fixture, or of a file that a run
/// wrote there: the SHA-256 of its bytes, hashed here.
fn file_sha(dir: &Path, name: &str) -> String {
    quarb::sha256_hex(&std::fs::read(dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}")))
}

/// The ancestry digest of a node under its parent's: the SHA-256 of
/// two lines (spec: Digests, "The chain and the nesting").
fn chained(parent: &str, own: &str) -> String {
    sha(&format!("{parent}\n{own}\n"))
}

/// The node digest of the element `line` of the specification's
/// example: the SHA-256 of its record's text.
fn node_of_line() -> String {
    sha(r#"{"":["text","widget"],"amount":["text","100"]}"#)
}

/// The ancestry digest of the element `line` of the specification's
/// example: the document above it holds the element's text as its
/// default projection and is the root of the chain.
fn of_line() -> String {
    chained(&sha(r#"{"":["text","widget"]}"#), &node_of_line())
}

/// The node digest of a row of `works.csv`: a row's record is its
/// cells, each a text.
fn node_of_row(title: &str, author: &str, books: &str) -> String {
    sha(&format!(
        r#"{{"author":["text","{author}"],"books":["text","{books}"],"title":["text","{title}"]}}"#
    ))
}

/// The ancestry digest of a row of `works.csv`: the file's root has
/// no property.
fn of_row(title: &str, author: &str, books: &str) -> String {
    chained(&sha("{}"), &node_of_row(title, author, books))
}

/// The node digest of the second row of the table `books` of
/// `lib.db`.
fn node_of_histories() -> String {
    sha(r#"{"id":["number","2"],"title":["text","Histories"],"year":["number","-430"]}"#)
}

/// The ancestry digest of the second row of the table `books` of
/// `lib.db`: the database, the table, the row, a link each.
fn of_histories() -> String {
    chained(&chained(&sha("{}"), &sha("{}")), &node_of_histories())
}

/// An entry bears a digest of its node where the run asks for it,
/// after the digest's mark: after the path where the node has
/// nothing else to say, after the instant, and after the identifier.
/// The ancestry digest is the one `:ancestry-digest` answers for the
/// node, and the specification's formula gives it. The same read
/// with no switch has no digest (the user's words: "--prov writes no
/// digest"). The three stand in the order node, ancestry, subtree,
/// whatever the order of their switches.
///
/// A digest's switch asks for a provenance layer of digests too, so
/// under the string that the query reads stands the layer's entry,
/// the digests alone: the first read with a switch holds both lines,
/// and `results` leaves the layer's out of the others.
#[test]
fn an_entry_bears_the_digests_that_the_run_asks_for() {
    let d = fixture("entry");
    let line = of_line();
    // (what the tool printed when this was built)
    assert_eq!(
        line,
        "0df64b51a6df8f50141c90e2c53e03f45771b8e1a87ddf5cd836613bfc1a95d5"
    );
    assert_eq!(quiet(&d, &["/line | :ancestry-digest", "line.xml"]), line);
    // with no switch: the place, and no digest
    assert_eq!(
        quiet(&d, &["--reproducible", "/line | :provenance", "line.xml"]),
        "?line:/line"
    );
    // with its switch: the digest after `**`, and under the result
    // the entry of the layer of digests
    assert_eq!(
        quiet(
            &d,
            &[
                "--reproducible",
                "--ancestry-digest",
                "/line | :provenance",
                "line.xml"
            ]
        ),
        format!("?line:/line**{line}\n    **{line}")
    );
    // after the instant, which is the file's modification time here
    assert_eq!(
        quiet(&d, &["/line | :provenance", "line.xml"]),
        format!("?line:/line@{AT}")
    );
    assert_eq!(
        results(&quiet(
            &d,
            &["--ancestry-digest", "/line | :provenance", "line.xml"]
        )),
        format!("?line:/line@{AT}**{line}")
    );
    // the root of the source: its ancestry digest is its node digest
    assert_eq!(
        results(&quiet(
            &d,
            &[
                "--reproducible",
                "--ancestry-digest",
                "^ | :provenance",
                "line.xml"
            ]
        )),
        format!("?line:/**{}", sha(r#"{"":["text","widget"]}"#))
    );
    // after the identifier, where the source gives the datum one
    let histories = of_histories();
    assert_eq!(
        quiet(&d, &["/lib/books/2 | :ancestry-digest", "lib=lib.db"]),
        histories
    );
    assert_eq!(
        quiet(&d, &["/lib/books/2 | :provenance", "lib=lib.db"]),
        format!("?lib:/books/2@{AT}#books/2")
    );
    assert_eq!(
        results(&quiet(
            &d,
            &[
                "--ancestry-digest",
                "/lib/books/2 | :provenance",
                "lib=lib.db"
            ]
        )),
        format!("?lib:/books/2@{AT}#books/2**{histories}")
    );
    assert_eq!(
        results(&quiet(
            &d,
            &[
                "--reproducible",
                "--ancestry-digest",
                "/lib/books/2 | :provenance",
                "lib=lib.db"
            ]
        )),
        format!("?lib:/books/2#books/2**{histories}")
    );
    // the chain begins at the source's root, and a source mounted
    // alone is named as it would be beside others: the entry is the
    // same where the command line gives the source no name
    assert_eq!(
        results(&quiet(
            &d,
            &[
                "--reproducible",
                "--ancestry-digest",
                "/books/2 | :provenance",
                "lib.db"
            ]
        )),
        format!("?lib:/books/2#books/2**{histories}")
    );
    // an entry of a value: the property stands in the datum's address
    // and the digest is its node's
    assert_eq!(
        results(&quiet(
            &d,
            &[
                "--reproducible",
                "--ancestry-digest",
                "/line::amount | $_:%provenance:text",
                "line.xml"
            ]
        )),
        format!("?line:/line::amount**{line}")
    );
    // each of the three by its own switch, after its own mark: the
    // node digest by the formula, and the subtree digest as the
    // node's own key answers it, which is another number than the
    // two here
    let node = node_of_histories();
    assert_eq!(
        quiet(&d, &["/lib/books/2 | :node-digest", "lib=lib.db"]),
        node
    );
    let subtree = quiet(&d, &["/lib/books/2 | :subtree-digest", "lib=lib.db"]);
    assert!(
        subtree.len() == 64 && subtree != node && subtree != histories,
        "{subtree}"
    );
    let asked = |switches: &[&str]| {
        let mut args = vec!["--reproducible"];
        args.extend(switches);
        args.extend(["/lib/books/2 | :provenance", "lib=lib.db"]);
        results(&quiet(&d, &args))
    };
    assert_eq!(
        asked(&["--node-digest"]),
        format!("?lib:/books/2#books/2*{node}")
    );
    assert_eq!(
        asked(&["--subtree-digest"]),
        format!("?lib:/books/2#books/2***{subtree}")
    );
    // together, in the order node, ancestry, subtree, whatever the
    // order of the switches
    assert_eq!(
        asked(&["--subtree-digest", "--ancestry-digest", "--node-digest"]),
        format!("?lib:/books/2#books/2*{node}**{histories}***{subtree}")
    );
    assert_eq!(
        asked(&["--subtree-digest", "--node-digest"]),
        format!("?lib:/books/2#books/2*{node}***{subtree}")
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A digest belongs to its entry: a value of two origins carries
/// two, each its own node's, in one source and across two, where
/// the run asks for the digest, and none where it does not.
#[test]
fn a_value_of_two_origins_carries_two_digests() {
    let d = fixture("two");
    let (iliad, odyssey) = (
        of_row("Iliad", "Homer", "24"),
        of_row("Odyssey", "Homer", "24"),
    );
    assert_eq!(
        quiet(&d, &["/row[1..2] | :ancestry-digest", "works.csv"]),
        format!("{iliad}\n{odyssey}")
    );
    let sum = "/row[1..2]::books<int> @| sum | $_:%provenance:text";
    // with no switch: two entries after one question mark, no digest
    assert_eq!(
        quiet(&d, &["--reproducible", sum, "works.csv"]),
        "?works:/row[1]::books;works:/row[2]::books"
    );
    // with the switch: a digest an entry, in the string and in the
    // line of the layer of digests under it
    assert_eq!(
        quiet(
            &d,
            &["--reproducible", "--ancestry-digest", sum, "works.csv"]
        ),
        format!(
            "?works:/row[1]::books**{iliad};works:/row[2]::books**{odyssey}\n    \
             **{iliad};**{odyssey}"
        )
    );
    // the same file under two names: two sources, two entries, and
    // one digest, which moves with no name a source is mounted under
    let both = "/*/row[2]::books<int> @| sum | $_:%provenance:text";
    assert_eq!(
        results(&quiet(
            &d,
            &[
                "--reproducible",
                "--ancestry-digest",
                both,
                "a=works.csv",
                "b=works.csv"
            ]
        )),
        format!("?a:/row[2]::books**{odyssey};b:/row[2]::books**{odyssey}")
    );
    // two digests asked: each entry bears its own node's two
    let node = node_of_row("Odyssey", "Homer", "24");
    assert_eq!(
        results(&quiet(
            &d,
            &[
                "--reproducible",
                "--node-digest",
                "--ancestry-digest",
                both,
                "a=works.csv",
                "b=works.csv"
            ]
        )),
        format!("?a:/row[2]::books*{node}**{odyssey};b:/row[2]::books*{node}**{odyssey}")
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The record form of an entry names the three digests after `dpid`,
/// as the components `node-digest`, `ancestry-digest` and
/// `subtree-digest`, each null where no switch asked for it: in
/// `:%provenance`, in each record of `:@provenance`, and as one
/// component by the field colon, on a node and on a value.
#[test]
fn the_record_form_names_the_three_digests_after_dpid() {
    let d = fixture("record");
    let (node, line) = (node_of_line(), of_line());
    // an entry's record as it prints, to its `query`: a digest is
    // null, or its text in quotes
    let members = |field: &str, [n, a, s]: [&str; 3]| {
        format!(
            "source = \"line\"; path = \"/line\"; field = {field}; instant = null; \
             instant-from = null; dpid = null; node-digest = {n}; ancestry-digest = {a}; \
             subtree-digest = {s}; claim = null; count = null; at-most = null; query = null"
        )
    };
    let (of_node, of_ancestry) = (format!("\"{node}\""), format!("\"{line}\""));
    // with no switch the three are null
    let plain = |q: &str| quiet(&d, &["--reproducible", q, "line.xml"]);
    assert_eq!(
        plain("/line | :%provenance"),
        format!(
            "%({}; elided = 0; text = \"?line:/line\")",
            members("null", ["null"; 3])
        )
    );
    assert_eq!(
        plain("/line | :@provenance"),
        format!("@(%({}))", members("null", ["null"; 3]))
    );
    assert_eq!(plain("/line | :%provenance:ancestry-digest"), "null");
    // with a digest's switch, that digest
    let one = |q: &str| {
        results(&quiet(
            &d,
            &["--reproducible", "--ancestry-digest", q, "line.xml"],
        ))
    };
    let asked = ["null", of_ancestry.as_str(), "null"];
    assert_eq!(
        one("/line | :%provenance"),
        format!(
            "%({}; elided = 0; text = \"?line:/line**{line}\")",
            members("null", asked)
        )
    );
    assert_eq!(
        one("/line | :@provenance"),
        format!("@(%({}))", members("null", asked))
    );
    assert_eq!(one("/line | :%provenance:ancestry-digest"), line);
    // on a value: the entry's field, and the same digest
    assert_eq!(
        one("/line::amount | $_:%provenance"),
        format!(
            "%({}; elided = 0; text = \"?line:/line::amount**{line}\")",
            members("\"amount\"", asked)
        )
    );
    assert_eq!(one("/line::amount | $_:%provenance:ancestry-digest"), line);
    // the three together: the element has no child, so its subtree
    // digest is its node digest
    assert_eq!(
        results(&quiet(
            &d,
            &[
                "--reproducible",
                "--node-digest",
                "--ancestry-digest",
                "--subtree-digest",
                "/line | :%provenance",
                "line.xml"
            ]
        )),
        format!(
            "%({}; elided = 0; text = \"?line:/line*{node}**{line}***{node}\")",
            members(
                "null",
                [of_node.as_str(), of_ancestry.as_str(), of_node.as_str()]
            )
        )
    );
    // beside an identifier
    let histories = of_histories();
    let beside = "/lib/books/2 | :%provenance | %(:dpid; :ancestry-digest)";
    assert_eq!(
        quiet(&d, &["--reproducible", beside, "lib=lib.db"]),
        "%(dpid = \"books/2\"; ancestry-digest = null)"
    );
    assert_eq!(
        results(&quiet(
            &d,
            &["--reproducible", "--ancestry-digest", beside, "lib=lib.db"]
        )),
        format!("%(dpid = \"books/2\"; ancestry-digest = \"{histories}\")")
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// What the layer holds, in each of its forms: the place under
/// `--prov`, with no digest; the place and a digest where the
/// digest's switch stands beside `--prov`; and the digest with no
/// place where the switch stands alone, which asks for a provenance
/// layer of digests (the user's words: "whether it's digest-only or
/// not, it goes in the same layer"). The forms are the line under a
/// result, the entry's record in the document of `--json` and in a
/// layer written apart, the provenance string in a cell of a layer
/// that is a delimited file, and the layer saved beside a result.
#[test]
fn the_layer_holds_the_digests_asked_in_every_form() {
    let d = fixture("layer");
    let (iliad, odyssey) = (
        of_row("Iliad", "Homer", "24"),
        of_row("Odyssey", "Homer", "24"),
    );
    // under each result, a line a field
    let record = "/row[1] | %(t = ::title; n = 1)";
    assert_eq!(
        quiet(&d, &["--reproducible", "--prov", record, "works.csv"]),
        "%(t = \"Iliad\"; n = 1)\n    t  works:/row[1]::title\n    n"
    );
    assert_eq!(
        quiet(
            &d,
            &[
                "--reproducible",
                "--prov",
                "--ancestry-digest",
                record,
                "works.csv"
            ]
        ),
        format!("%(t = \"Iliad\"; n = 1)\n    t  works:/row[1]::title**{iliad}\n    n")
    );
    assert_eq!(
        quiet(
            &d,
            &["--reproducible", "--ancestry-digest", record, "works.csv"]
        ),
        format!("%(t = \"Iliad\"; n = 1)\n    t  **{iliad}\n    n")
    );
    // a node result: its own entry
    let under = |switches: &[&str]| {
        let mut args = switches.to_vec();
        args.extend(["/row[1]", "works.csv"]);
        quiet(&d, &args)
    };
    assert_eq!(
        under(&["--reproducible", "--prov"]),
        "/row[1]\n    works:/row[1]"
    );
    assert_eq!(
        under(&["--reproducible", "--prov", "--ancestry-digest"]),
        format!("/row[1]\n    works:/row[1]**{iliad}")
    );
    assert_eq!(
        under(&["--reproducible", "--ancestry-digest"]),
        format!("/row[1]\n    **{iliad}")
    );
    // the instant stands in an entry whatever else the entry holds,
    // before the digests
    assert_eq!(
        under(&["--prov", "--ancestry-digest"]),
        format!("/row[1]\n    works:/row[1]@{AT}**{iliad}")
    );
    assert_eq!(
        under(&["--ancestry-digest"]),
        format!("/row[1]\n    @{AT}**{iliad}")
    );
    // each by its own switch, and the three in their order whatever
    // the order of the switches: a row of the file has no child, so
    // its subtree digest is its node digest
    let node = node_of_row("Iliad", "Homer", "24");
    assert_eq!(
        under(&["--reproducible", "--node-digest"]),
        format!("/row[1]\n    *{node}")
    );
    assert_eq!(
        under(&[
            "--reproducible",
            "--subtree-digest",
            "--ancestry-digest",
            "--node-digest"
        ]),
        format!("/row[1]\n    *{node}**{iliad}***{node}")
    );
    assert_eq!(
        under(&[
            "--reproducible",
            "--prov",
            "--subtree-digest",
            "--ancestry-digest",
            "--node-digest"
        ]),
        format!("/row[1]\n    works:/row[1]*{node}**{iliad}***{node}")
    );
    // the entry's record, thirteen members: with its place or with
    // none, with the ancestry digest or with none
    let entry = |place: Option<(usize, &str)>, digest: Option<&str>| {
        let (source, path, field) = match place {
            Some((row, field)) => (
                "\"w\"".to_string(),
                format!("\"/row[{row}]\""),
                format!("\"{field}\""),
            ),
            None => ("null".to_string(), "null".to_string(), "null".to_string()),
        };
        let digest = digest.map_or("null".to_string(), |digest| format!("\"{digest}\""));
        format!(
            "{{\"source\": {source}, \"path\": {path}, \"field\": {field}, \
             \"instant\": null, \"instant-from\": null, \"dpid\": null, \
             \"node-digest\": null, \"ancestry-digest\": {digest}, \
             \"subtree-digest\": null, \"claim\": null, \"count\": null, \
             \"at-most\": null, \"query\": null}}"
        )
    };
    let document = |switches: &[&str]| {
        let mut args = vec!["--reproducible"];
        args.extend(switches);
        args.extend(["--json", "/w/row[1]::title", "w=works.csv"]);
        quiet(&d, &args)
    };
    let whole = |entry: &str| {
        format!(
            "{{\"results\": [\"Iliad\"], \"provenance\": [[{entry}]], \
             \"mounts\": {{\"w\": \"works.csv\"}}, \"diagnostics\": []}}"
        )
    };
    assert_eq!(
        document(&["--prov"]),
        whole(&entry(Some((1, "title")), None))
    );
    assert_eq!(
        document(&["--prov", "--ancestry-digest"]),
        whole(&entry(Some((1, "title")), Some(&iliad)))
    );
    assert_eq!(
        document(&["--ancestry-digest"]),
        whole(&entry(None, Some(&iliad)))
    );
    // written apart: the answer as without the switch, the layer in
    // its file
    assert_eq!(
        document(&["--prov=layer.json", "--ancestry-digest"]),
        "[\"Iliad\"]"
    );
    assert_eq!(
        text(&d, "layer.json"),
        format!("[[{}]]\n", entry(Some((1, "title")), Some(&iliad)))
    );
    // a cell of a delimited layer is the provenance string
    let table = |switches: &[&str]| {
        let mut args = vec!["--reproducible"];
        args.extend(switches);
        args.extend([
            "--csv",
            "/w/row[1..2] | %(::title; ::author)",
            "w=works.csv",
        ]);
        quiet(&d, &args)
    };
    assert_eq!(
        table(&["--prov=plain.csv"]),
        "title,author\nIliad,Homer\nOdyssey,Homer"
    );
    assert_eq!(
        text(&d, "plain.csv"),
        "title,author\n\
         ?w:/row[1]::title,?w:/row[1]::author\n\
         ?w:/row[2]::title,?w:/row[2]::author\n"
    );
    assert_eq!(
        table(&["--prov=layer.csv", "--ancestry-digest"]),
        "title,author\nIliad,Homer\nOdyssey,Homer"
    );
    assert_eq!(
        text(&d, "layer.csv"),
        format!(
            "title,author\n\
             ?w:/row[1]::title**{iliad},?w:/row[1]::author**{iliad}\n\
             ?w:/row[2]::title**{odyssey},?w:/row[2]::author**{odyssey}\n"
        )
    );
    // a layer saved beside a result
    assert_eq!(
        qua(
            &d,
            &[
                "--reproducible",
                "--prov",
                "--ancestry-digest",
                "--save",
                "saved.json",
                "/w/row[2] | %(::title)",
                "w=works.csv"
            ]
        ),
        (
            String::new(),
            "saved 1 row(s) to saved.json\nsaved the provenance to saved.prov.json".to_string(),
            true
        )
    );
    assert_eq!(
        text(&d, "saved.prov.json"),
        format!(
            "[{{\"title\": [{}]}}]\n",
            entry(Some((2, "title")), Some(&odyssey))
        )
    );
    // a digest's switch alone beside a save: the layer of digests is
    // saved beside the result
    assert_eq!(
        qua(
            &d,
            &[
                "--reproducible",
                "--ancestry-digest",
                "--save",
                "digests.json",
                "/w/row[2] | %(::title)",
                "w=works.csv"
            ]
        ),
        (
            String::new(),
            "saved 1 row(s) to digests.json\nsaved the provenance to digests.prov.json".to_string(),
            true
        )
    );
    assert_eq!(
        text(&d, "digests.prov.json"),
        format!("[{{\"title\": [{}]}}]\n", entry(None, Some(&odyssey)))
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The file of the table of mounts as a run of the fixture writes
/// it, from its `origins` on: the settings, then the digests.
fn tail_of(dir: &Path, name: &str) -> String {
    let meta = text(dir, name);
    let at = meta
        .find("\"origins\": ")
        .unwrap_or_else(|| panic!("{name}: {meta}"));
    meta[at..].trim_end().to_string()
}

/// The file of the table of mounts always holds the file digest of
/// each source that is a file, the SHA-256 of its bytes, under the
/// source's name as `mounts` has it, and of the model. A SQLite
/// database is a file, and its digest is taken over its bytes; a
/// directory is none and has no member. After them stand the file
/// digests of what the run wrote: of the provenance layer's own file, as
/// `provenance-digest`, and of the saved result's, as
/// `result-digest`, where the run saved one. No subtree digest is
/// written without its switch.
#[test]
fn the_meta_holds_the_file_digests() {
    let d = fixture("meta");
    let (works, shelf, lib, model) = (
        file_sha(&d, "works.csv"),
        file_sha(&d, "shelf.json"),
        file_sha(&d, "lib.db"),
        file_sha(&d, "lib.model"),
    );
    // (the bytes of the delimited file are the fixture's own)
    assert_eq!(
        works,
        "1ab403624ed54c19e21acf1e8647bbf0a2f9d7ea4dc3bd7a68a54390805b397e"
    );
    quiet(
        &d,
        &[
            "--reproducible",
            "--prov=one.json",
            "--json",
            "/w/row[1]::title",
            "w=works.csv",
        ],
    );
    let meta = text(&d, "one.json.meta.json");
    assert!(
        meta.starts_with(
            "{\"mounts\": {\"w\": \"works.csv\"}, \"query\": \"/w/row[1]::title\", \"engine\": \""
        ),
        "{meta}"
    );
    // the result went to the screen: the layer's file is the one
    // file the run wrote
    assert_eq!(
        tail_of(&d, "one.json.meta.json"),
        format!(
            "\"origins\": 8, \"reproducible\": true, \"file-digests\": {{\"w\": \"{works}\"}}, \
             \"provenance-digest\": \"{}\"}}",
            file_sha(&d, "one.json")
        )
    );
    // four sources: three files and a directory
    quiet(
        &d,
        &[
            "--reproducible",
            "--prov=four.json",
            "--json",
            "/w/row[1]::title",
            "w=works.csv",
            "s=shelf.json",
            "lib=lib.db",
            "t=texts/",
        ],
    );
    let meta = text(&d, "four.json.meta.json");
    assert!(
        meta.starts_with(
            "{\"mounts\": {\"w\": \"works.csv\", \"s\": \"shelf.json\", \"lib\": \"lib.db\", \
             \"t\": \"texts/\"}, "
        ),
        "{meta}"
    );
    assert_eq!(
        tail_of(&d, "four.json.meta.json"),
        format!(
            "\"origins\": 8, \"reproducible\": true, \"file-digests\": {{\"w\": \"{works}\", \
             \"s\": \"{shelf}\", \"lib\": \"{lib}\"}}, \"provenance-digest\": \"{}\"}}",
            file_sha(&d, "four.json")
        )
    );
    // a source mounted alone stands under its name, in `mounts` and
    // under each digest; the model's digest follows the sources'
    quiet(
        &d,
        &[
            "--reproducible",
            "--model",
            "lib.model",
            "--prov=model.json",
            "--json",
            "&works | ::title",
            "shelf.json",
        ],
    );
    let meta = text(&d, "model.json.meta.json");
    assert!(
        meta.starts_with("{\"mounts\": {\"shelf\": \"shelf.json\"}, "),
        "{meta}"
    );
    assert_eq!(
        tail_of(&d, "model.json.meta.json"),
        format!(
            "\"origins\": 8, \"reproducible\": true, \"model\": \"lib.model\", \
             \"file-digests\": {{\"shelf\": \"{shelf}\"}}, \"model-digest\": \"{model}\", \
             \"provenance-digest\": \"{}\"}}",
            file_sha(&d, "model.json")
        )
    );
    // where `--prov-meta` names the file, and beside a saved result,
    // whose file has its digest too
    quiet(
        &d,
        &[
            "--reproducible",
            "--prov=named.json",
            "--prov-meta=run.meta",
            "--json",
            "/row[1]::title",
            "works.csv",
        ],
    );
    assert_eq!(
        tail_of(&d, "run.meta"),
        format!(
            "\"origins\": 8, \"reproducible\": true, \"file-digests\": {{\"works\": \"{works}\"}}, \
             \"provenance-digest\": \"{}\"}}",
            file_sha(&d, "named.json")
        )
    );
    let (_, err, good) = qua(
        &d,
        &[
            "--reproducible",
            "--prov",
            "--save",
            "saved.json",
            "/lib/books/2 | %(::title)",
            "lib=lib.db",
        ],
    );
    assert!(good, "{err}");
    assert_eq!(
        tail_of(&d, "saved.prov.json.meta.json"),
        format!(
            "\"origins\": 8, \"reproducible\": true, \"file-digests\": {{\"lib\": \"{lib}\"}}, \
             \"provenance-digest\": \"{}\", \"result-digest\": \"{}\"}}",
            file_sha(&d, "saved.prov.json"),
            file_sha(&d, "saved.json")
        )
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A document on standard input is no file: its source has no file
/// digest, whatever stands in the working directory under the name
/// the table of mounts has for it, `stdin`. The layer's file is one,
/// and has its digest.
#[test]
fn standard_input_has_no_file_digest() {
    use std::io::Write as _;
    let d = fixture("stdin");
    std::fs::write(d.join("stdin"), "a file of that name\n").unwrap();
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", &d)
        .env_remove("QUARB_TRACK")
        .current_dir(&d)
        .args([
            "--reproducible",
            "--prov=in.json",
            "--json",
            "/works/1::title",
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(SHELF.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "[\"Iliad\"]");
    let meta = text(&d, "in.json.meta.json");
    assert!(
        meta.starts_with("{\"mounts\": {\"stdin\": \"stdin\"}, "),
        "{meta}"
    );
    assert_eq!(
        tail_of(&d, "in.json.meta.json"),
        format!(
            "\"origins\": 8, \"reproducible\": true, \"file-digests\": {{}}, \
             \"provenance-digest\": \"{}\"}}",
            file_sha(&d, "in.json")
        )
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `--tree-digest` goes where the file of the table of mounts is
/// written: the file then holds the subtree digest of each source's
/// root, what `:subtree-digest` answers there, under the source's
/// name (the user's words: "the full digest gets --tree-digest";
/// through the working pins of 0.80 the switch was written
/// `--subtree-digest`). A directory has one, though it has no file
/// digest. `--subtree-digest` asks for an entry's own subtree digest
/// and writes nothing into this file.
#[test]
fn tree_digest_writes_each_sources_root() {
    let d = fixture("source");
    let (works, shelf, lib) = (
        file_sha(&d, "works.csv"),
        file_sha(&d, "shelf.json"),
        file_sha(&d, "lib.db"),
    );
    let sources = ["w=works.csv", "s=shelf.json", "lib=lib.db", "t=texts/"];
    let root_of = |name: &str| {
        let mut args = vec![format!("/{name} | :subtree-digest")];
        args.extend(sources.iter().map(|s| s.to_string()));
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        quiet(&d, &args)
    };
    let (of_w, of_s, of_lib, of_t) = (root_of("w"), root_of("s"), root_of("lib"), root_of("t"));
    for digest in [&of_w, &of_s, &of_lib, &of_t] {
        assert!(digest.len() == 64, "{digest}");
    }
    let mut args = vec![
        "--reproducible",
        "--prov=sub.json",
        "--json",
        "--tree-digest",
        "/w/row[1]::title",
    ];
    args.extend(sources);
    quiet(&d, &args);
    assert_eq!(
        tail_of(&d, "sub.json.meta.json"),
        format!(
            "\"origins\": 8, \"reproducible\": true, \"file-digests\": {{\"w\": \"{works}\", \
             \"s\": \"{shelf}\", \"lib\": \"{lib}\"}}, \"tree-digests\": {{\"w\": \"{of_w}\", \
             \"s\": \"{of_s}\", \"lib\": \"{of_lib}\", \"t\": \"{of_t}\"}}, \
             \"provenance-digest\": \"{}\"}}",
            file_sha(&d, "sub.json")
        )
    );
    // a source's root digests alike under a name and with none: a
    // source mounted alone stands under its own name
    let apex = quiet(&d, &["^ | :subtree-digest", "works.csv"]);
    assert_eq!(apex, of_w);
    quiet(
        &d,
        &[
            "--reproducible",
            "--prov=apex.csv",
            "--csv",
            "--tree-digest",
            "/row[1] | %(::title)",
            "works.csv",
        ],
    );
    assert_eq!(
        tail_of(&d, "apex.csv.meta.json"),
        format!(
            "\"origins\": 8, \"reproducible\": true, \"file-digests\": {{\"works\": \"{works}\"}}, \
             \"tree-digests\": {{\"works\": \"{apex}\"}}, \"provenance-digest\": \"{}\"}}",
            file_sha(&d, "apex.csv")
        )
    );
    // under a model the sources stand under their names still, and
    // the model's own digest is the file's
    quiet(
        &d,
        &[
            "--reproducible",
            "--model",
            "lib.model",
            "--prov=under.json",
            "--json",
            "--tree-digest",
            "/s/works/1::title",
            "s=shelf.json",
            "w=works.csv",
        ],
    );
    assert_eq!(
        tail_of(&d, "under.json.meta.json"),
        format!(
            "\"origins\": 8, \"reproducible\": true, \"model\": \"lib.model\", \
             \"file-digests\": {{\"s\": \"{shelf}\", \"w\": \"{works}\"}}, \
             \"model-digest\": \"{}\", \
             \"tree-digests\": {{\"s\": \"{of_s}\", \"w\": \"{of_w}\"}}, \
             \"provenance-digest\": \"{}\"}}",
            file_sha(&d, "lib.model"),
            file_sha(&d, "under.json")
        )
    );
    // beside a saved result
    let (_, err, good) = qua(
        &d,
        &[
            "--reproducible",
            "--prov",
            "--save",
            "saved.json",
            "--tree-digest",
            "/row[1] | %(::title)",
            "works.csv",
        ],
    );
    assert!(good, "{err}");
    assert_eq!(
        tail_of(&d, "saved.prov.json.meta.json"),
        format!(
            "\"origins\": 8, \"reproducible\": true, \"file-digests\": {{\"works\": \"{works}\"}}, \
             \"tree-digests\": {{\"works\": \"{apex}\"}}, \"provenance-digest\": \"{}\", \
             \"result-digest\": \"{}\"}}",
            file_sha(&d, "saved.prov.json"),
            file_sha(&d, "saved.json")
        )
    );
    // `--subtree-digest` is an entry's own: the layer's entry bears
    // the subtree digest of its node, a row with no child here, and
    // the file holds no source's
    let entry = |layer: &str, switches: &[&str]| {
        let mut args = vec!["--reproducible", "--json"];
        args.extend(switches);
        args.extend(["/w/row[1]::title", "w=works.csv"]);
        quiet(&d, &args);
        text(&d, layer)
    };
    let own = entry("own.json", &["--prov=own.json", "--subtree-digest"]);
    assert!(
        own.contains(&format!(
            "\"ancestry-digest\": null, \"subtree-digest\": \"{}\", ",
            node_of_row("Iliad", "Homer", "24")
        )),
        "{own}"
    );
    assert_eq!(
        tail_of(&d, "own.json.meta.json"),
        format!(
            "\"origins\": 8, \"reproducible\": true, \"file-digests\": {{\"w\": \"{works}\"}}, \
             \"provenance-digest\": \"{}\"}}",
            file_sha(&d, "own.json")
        )
    );
    // the two switches side by side: the same layer, and each
    // source's root in the file
    assert_eq!(
        entry(
            "both.json",
            &["--prov=both.json", "--subtree-digest", "--tree-digest"]
        ),
        own
    );
    assert_eq!(
        tail_of(&d, "both.json.meta.json"),
        format!(
            "\"origins\": 8, \"reproducible\": true, \"file-digests\": {{\"w\": \"{works}\"}}, \
             \"tree-digests\": {{\"w\": \"{of_w}\"}}, \"provenance-digest\": \"{}\"}}",
            file_sha(&d, "both.json")
        )
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `--tree-digest` is refused where no file of the table of mounts
/// is written, in words that name `--prov=FILE`: with no layer
/// asked, with the layer shown under the results or in the one
/// document of `--json`, and with a layer of digests shown there.
/// Nothing is run. `--subtree-digest`, which was this switch's name
/// through the working pins of 0.80, is an entry's own now and is
/// taken there.
#[test]
fn tree_digest_is_refused_where_no_meta_is_written() {
    let d = fixture("refused");
    const WORDS: &str = "Error: --tree-digest writes the tree digest of each source \
                         into the file of the table of mounts, which stands beside a provenance \
                         layer written apart, and this run writes none: give the provenance \
                         layer a file, --prov=FILE, or save the result with it, --save FILE \
                         --prov (beside --prov-fd=N, or --prov with a descriptor's path, name \
                         the file itself, --prov-meta=FILE)";
    for switches in [
        &["--tree-digest"][..],
        &["--prov", "--tree-digest"],
        &["--prov", "--json", "--tree-digest"],
        &["--save", "out.json", "--tree-digest"],
        &["--ancestry-digest", "--tree-digest"],
    ] {
        let mut args = vec!["--reproducible"];
        args.extend(switches);
        args.extend(["/row[1]::title", "works.csv"]);
        assert_eq!(refused(&d, &args), WORDS, "{switches:?}");
    }
    assert!(!d.join("out.json").exists());
    // the entry's own subtree digest, under the result
    assert_eq!(
        quiet(
            &d,
            &[
                "--reproducible",
                "--subtree-digest",
                "/row[1]::title",
                "works.csv"
            ]
        ),
        format!("Iliad\n    ***{}", node_of_row("Iliad", "Homer", "24"))
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A layer that goes to a descriptor has no name for the file to
/// stand beside: the switch is refused there too, and taken where
/// `--prov-meta` names the file. The file then holds no
/// `provenance-digest`: a layer that went to a descriptor is no file
/// of a name.
#[cfg(unix)]
#[test]
fn tree_digest_beside_a_descriptor_wants_the_files_name() {
    let d = fixture("descriptor");
    let sh = |script: &str| {
        let out = std::process::Command::new("sh")
            .env("QUARB_LOCALE", "C")
            .env("QUA", env!("CARGO_BIN_EXE_qua"))
            .current_dir(&d)
            .args(["-c", script])
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stderr).trim().to_string(),
        )
    };
    for switch in ["--prov-fd=3", "--prov=/dev/fd/3"] {
        let (good, err) = sh(&format!(
            "\"$QUA\" --reproducible --csv {switch} --tree-digest '/row[1] | %(::title)' \
             works.csv 3> layer.csv"
        ));
        assert!(!good, "{switch}");
        assert!(
            err.starts_with("Error: --tree-digest writes the tree digest")
                && err.contains("--prov=FILE")
                && err.ends_with("name the file itself, --prov-meta=FILE)"),
            "{switch}: {err}"
        );
    }
    let (good, err) = sh(
        "\"$QUA\" --reproducible --csv --prov-fd=3 --prov-meta=run.meta --tree-digest \
         '/row[1] | %(::title)' works.csv 3> layer.csv",
    );
    assert!(good, "{err}");
    let apex = quiet(&d, &["^ | :subtree-digest", "works.csv"]);
    assert_eq!(
        tail_of(&d, "run.meta"),
        format!(
            "\"origins\": 8, \"reproducible\": true, \"file-digests\": {{\"works\": \"{}\"}}, \
             \"tree-digests\": {{\"works\": \"{apex}\"}}}}",
            file_sha(&d, "works.csv")
        )
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A line of the export bears the digests that its switches ask
/// for, after the data point's identifier, each after its stars and
/// in the order node, ancestry, subtree, and nothing of them without
/// a switch: the export is then what it was. The spelling of the
/// line waits for the Darbor grammar.
#[test]
fn the_export_writes_the_digests_its_switches_ask_for() {
    let d = fixture("export");
    let (node, histories) = (node_of_histories(), of_histories());
    let record = "/lib/books/2 | %(::title; ::year)";
    let export = |switches: &[&str], query: &str, source: &str| {
        let mut args = vec!["--reproducible", "--kaiv"];
        args.extend(switches);
        args.extend([query, source]);
        quiet(&d, &args)
    };
    // the two lines of the record's fields, each with what stands
    // after its identifier
    let lines = |digests: &str| {
        format!(
            ".!kaiv\n.?q lib=lib.db\n.?src1 lib.db\n\n[/@results]\n\
             ?src1#books-2{digests}\ntitle=Histories\n\
             !int?src1#books-2{digests}\nyear=-430\n[]"
        )
    };
    assert_eq!(
        export(&[], record, "lib=lib.db"),
        ".!kaiv\n.?q lib=lib.db\n.?src1 lib.db\n\n[/@results]\n?src1#books-2\ntitle=Histories\n\
         !int?src1#books-2\nyear=-430\n[]"
    );
    assert_eq!(
        export(&["--ancestry-digest"], record, "lib=lib.db"),
        lines(&format!("**{histories}"))
    );
    assert_eq!(
        export(&["--node-digest"], record, "lib=lib.db"),
        lines(&format!("*{node}"))
    );
    // the three in their order, whatever the order of the switches;
    // the subtree digest as the node's own key answers it
    let subtree = quiet(&d, &["/lib/books/2 | :subtree-digest", "lib=lib.db"]);
    assert_eq!(
        export(&["--subtree-digest"], record, "lib=lib.db"),
        lines(&format!("***{subtree}"))
    );
    assert_eq!(
        export(
            &["--subtree-digest", "--ancestry-digest", "--node-digest"],
            record,
            "lib=lib.db"
        ),
        lines(&format!("*{node}**{histories}***{subtree}"))
    );
    // a node result, and a value of two origins: a digest an entry
    assert_eq!(
        export(&["--ancestry-digest"], "/lib/books/2", "lib=lib.db"),
        format!(
            ".!kaiv\n.?q lib=lib.db\n.?src1 lib.db\n\n[/@results]\n\
             ?src1#books-2**{histories}\nnode=/lib/books/2\n[]"
        )
    );
    assert_eq!(
        export(
            &["--ancestry-digest"],
            "/row[1..2]::books<int> @| sum",
            "works.csv"
        ),
        format!(
            ".!kaiv\n.?q works.csv\n\n[/@results]\n!int?q#row-1**{};q#row-2**{}\nvalue=48\n[]",
            of_row("Iliad", "Homer", "24"),
            of_row("Odyssey", "Homer", "24")
        )
    );
    // the switch is no more the export's alone: with no `--kaiv` it
    // asks for a provenance layer of digests, where the command line
    // was refused through the working pins of 0.80
    assert_eq!(
        quiet(
            &d,
            &[
                "--reproducible",
                "--ancestry-digest",
                "/row[1]",
                "works.csv"
            ]
        ),
        format!("/row[1]\n    **{}", of_row("Iliad", "Homer", "24"))
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// An entry that stands for many is the source, the path that its
/// data points share and their count, and bears no digest, whatever
/// the run asks for: its three components are null. The count is
/// always kept, in a provenance layer of digests too, where it stands
/// alone (the user's ruling of 2026-12-23 on L124). A run that asks
/// for a digest and makes a provenance layer is told once that such
/// an entry bears none, with the switch that keeps every origin
/// (`ORIGINS_BOUND`): a run that asks for no digest is told nothing.
#[test]
fn an_entry_that_stands_for_many_bears_no_digest() {
    let d = fixture("many");
    const RECORD: &str = "%(source = \"works\"; path = \"/row\"; field = null; instant = null; \
                          instant-from = null; dpid = null; node-digest = null; \
                          ancestry-digest = null; subtree-digest = null; claim = null; count = 3; \
                          at-most = false; query = \"/row | ::books<int>\"; elided = 0; \
                          text = \"?works:/row×3\")";
    const TOLD: &str = "warning ORIGINS_BOUND (--node-digest): a value of the results was read from 3 data points, more \
                        origins than it keeps: its entry is their count and bears no digest; \
                        --origins=all keeps every origin, each with its digest. Keep every \
                        origin: qua man ORIGINS_BOUND";
    const TOLD_ONE: &str = "warning ORIGINS_BOUND (--ancestry-digest): a value of the results was read from 3 data points, more \
                        origins than it keeps: its entry is their count and bears no digest; \
                        --origins=all keeps every origin, each with its digest. Keep every \
                        origin: qua man ORIGINS_BOUND";
    let read = "/row::books<int> @| sum | $_:%provenance";
    let sum = "/row::books<int> @| sum";
    // standard output, and standard error, of a run that succeeds
    let many = |switches: &[&str], query: &str| {
        let mut args = vec!["--reproducible", "--origins", "1"];
        args.extend(switches);
        args.extend([query, "works.csv"]);
        let (out, err, ok) = qua(&d, &args);
        assert!(ok, "{args:?}: {err}");
        (out.trim_end().to_string(), err)
    };
    let three = ["--node-digest", "--ancestry-digest", "--subtree-digest"];
    // with no switch: the record, and nothing told
    assert_eq!(many(&[], read), (RECORD.to_string(), String::new()));
    // with every digest asked: the same record, under it the
    // provenance layer's line of digests, the count alone, and the
    // run told
    assert_eq!(
        many(&three, read),
        (format!("{RECORD}\n    ×3"), TOLD.to_string())
    );
    // what `--prov` prints of it, with no switch of a digest and
    // with the three
    assert_eq!(
        many(&["--prov"], sum),
        ("57\n    works:/row×3".to_string(), String::new())
    );
    let beside = [&["--prov"][..], &three].concat();
    assert_eq!(
        many(&beside, sum),
        ("57\n    works:/row×3".to_string(), TOLD.to_string())
    );
    // in a provenance layer of digests the count stands alone
    assert_eq!(
        many(&["--ancestry-digest"], sum),
        ("57\n    ×3".to_string(), TOLD_ONE.to_string())
    );
    // with every origin kept each entry bears its digest, and
    // nothing is told
    let (kept, told) = {
        let (out, err, ok) = qua(
            &d,
            &[
                "--reproducible",
                "--origins",
                "all",
                "--ancestry-digest",
                sum,
                "works.csv",
            ],
        );
        assert!(ok, "{err}");
        (out.trim_end().to_string(), err)
    };
    assert_eq!(told, "");
    assert_eq!(
        kept,
        format!(
            "57\n    **{};**{};**{}",
            of_row("Iliad", "Homer", "24"),
            of_row("Odyssey", "Homer", "24"),
            of_row("Histories", "Herodotus", "9")
        )
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A run that asks for no provenance and no digest has no layer: an
/// answer, a read of components of a node's provenance as data, a
/// delimited answer, each with nothing under it, and a plain save,
/// which writes one file. `:source` answers the name of a source
/// mounted alone, where it was null until 0.80.
#[test]
fn a_run_that_asks_no_provenance_has_no_layer() {
    let d = fixture("plain");
    assert_eq!(
        quiet(
            &d,
            &["/line | %(:name; ::amount; :source; :path)", "line.xml"]
        ),
        "%(name = \"line\"; amount = \"100\"; source = \"line\"; path = \"/line\")"
    );
    assert_eq!(
        quiet(
            &d,
            &[
                "/lib/books/2 | %(:source; :path; :instant; :dpid; :claim)",
                "lib=lib.db"
            ]
        ),
        format!(
            "%(source = \"lib\"; path = \"/books/2\"; instant = {AT}; dpid = \"books/2\"; \
             claim = null)"
        )
    );
    assert_eq!(
        quiet(
            &d,
            &["--csv", "/row[1..2] | %(::title; ::books)", "works.csv"]
        ),
        "title,books\nIliad,24\nOdyssey,24"
    );
    assert_eq!(
        qua(
            &d,
            &[
                "--reproducible",
                "--save",
                "plain.json",
                "/row[1] | %(::title)",
                "works.csv"
            ]
        ),
        (
            String::new(),
            "saved 1 row(s) to plain.json".to_string(),
            true
        )
    );
    assert_eq!(text(&d, "plain.json"), "[{\"title\": \"Iliad\"}]\n");
    assert!(!d.join("plain.prov.json").exists());
    assert!(!d.join("plain.json.meta.json").exists());
    let _ = std::fs::remove_dir_all(&d);
}
