//! `--save` beside `--prov` (the user's rulings of 2026-12-07, AS133
//! and AS134; spec: The Provenance Layer): the answer is saved as a
//! plain run saves it and the layer beside it, in the form the
//! answer is saved in, under the file's name with `.prov` before its
//! extension, `out.prov.json` beside `out.json`. The extension is
//! what follows the last dot of the name, a dot that opens the name
//! begins none, and a name with none takes `.prov` at its end. The
//! table of mounts and the run's settings are written beside the
//! layer. `--prov=FILE` names the layer's file, whose own name then
//! says its form as a saved file's does.
//!
//! Until 0.78 the two switches were refused together.

use std::path::{Path, PathBuf};

const BOOKS: &str = "id,title,author,year,shelf
war,War and Peace,tolstoy,1869,C1
karenina,Anna Karenina,tolstoy,1877,C1
sawyer,The Adventures of Tom Sawyer,twain,1876,C2
finn,Adventures of Huckleberry Finn,twain,1884,C2
";

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-prov-save-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("books.csv"), BOOKS).unwrap();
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
        .arg("--reproducible")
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

/// A run that saves: nothing printed, and the lines it says.
fn saved(dir: &Path, args: &[&str], said: &str) {
    assert_eq!(
        qua(dir, args),
        (String::new(), said.to_string(), true),
        "{args:?}"
    );
}

/// A run that is refused: nothing printed, and what it says.
fn refused(dir: &Path, args: &[&str], said: &str) {
    assert_eq!(
        qua(dir, args),
        (String::new(), said.to_string(), false),
        "{args:?}"
    );
}

/// What a query answers over the files of the directory.
fn answer(dir: &Path, args: &[&str]) -> String {
    let (out, err, ok) = qua(dir, args);
    assert!(ok, "{args:?}: {err}");
    assert_eq!(err, "", "{args:?}");
    out
}

fn text(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The names in the directory beside the fixture's own file.
fn written(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n != "books.csv")
        .collect();
    names.sort();
    names
}

/// The table of mounts as it is written beside a layer: the mounts
/// and the query first, the build's own version between, the run's
/// settings, the file digest of each source that is a file, the
/// SHA-256 of the file's bytes, hashed here, and last the seal: the
/// digests of the two files the run wrote, the provenance layer's
/// (`layer`) and the saved result's (`saved`), as the engine's own
/// reader of a file hashes them (until 0.80 the file ended with the
/// settings).
fn holds_the_mounts(dir: &Path, name: &str, query: &str, layer: &str, saved: &str) {
    let meta = text(dir, name);
    let opens = format!(
        "{{\"mounts\": {{\"books\": \"books.csv\"}}, \"query\": \"{query}\", \"engine\": \""
    );
    assert!(meta.starts_with(&opens), "{name}: {meta}");
    let closes = format!(
        "\"origins\": 8, \"reproducible\": true, \
         \"file-digests\": {{\"books\": \"{}\"}}, \
         \"provenance-digest\": \"{}\", \"result-digest\": \"{}\"}}",
        quarb::sha256_hex(BOOKS.as_bytes()),
        quarb::file_digest(&dir.join(layer)).unwrap(),
        quarb::file_digest(&dir.join(saved)).unwrap(),
    );
    assert!(meta.trim_end().ends_with(&closes), "{name}: {meta}");
}

const ROWS: &str = "/books/row[3..4] | %(::title; ::year)";
const M: &str = "books=books.csv";

/// An entry of the provenance layer as a `.json` file holds it, a
/// record of the thirteen keys (ten until 0.80, which had no digest):
/// a digest is null where no switch of the run asked for it.
fn entry(row: usize, field: &str) -> String {
    format!(
        "{{\"source\": \"books\", \"path\": \"/row[{row}]\", \"field\": {field}, \
         \"instant\": null, \"instant-from\": null, \"dpid\": null, \
         \"node-digest\": null, \"ancestry-digest\": null, \
         \"subtree-digest\": null, \"claim\": null, \
         \"count\": null, \"at-most\": null, \"query\": null}}"
    )
}

/// A `.json` save: the answer as a plain run saves it, the layer in
/// the answer's shape with the list of its entries at each value,
/// and the table of mounts beside the layer. The query that reads a
/// datum in the answer reads its provenance in the layer.
#[test]
fn a_json_save_has_its_layer_beside_it() {
    let d = fixture("json");
    saved(
        &d,
        &["--prov", "--save", "out.json", ROWS, M],
        "saved 2 row(s) to out.json\nsaved the provenance to out.prov.json",
    );
    assert_eq!(
        written(&d),
        ["out.json", "out.prov.json", "out.prov.json.meta.json"]
    );
    assert_eq!(
        text(&d, "out.json"),
        "[{\"title\": \"The Adventures of Tom Sawyer\", \"year\": \"1876\"},\n \
         {\"title\": \"Adventures of Huckleberry Finn\", \"year\": \"1884\"}]\n"
    );
    assert_eq!(
        text(&d, "out.prov.json"),
        format!(
            "[{{\"title\": [{}], \"year\": [{}]}},\n {{\"title\": [{}], \"year\": [{}]}}]\n",
            entry(3, "\"title\""),
            entry(3, "\"year\""),
            entry(4, "\"title\""),
            entry(4, "\"year\""),
        )
    );
    holds_the_mounts(
        &d,
        "out.prov.json.meta.json",
        ROWS,
        "out.prov.json",
        "out.json",
    );
    // a plain run saves the same answer
    saved(
        &d,
        &["--save", "plain.json", ROWS, M],
        "saved 2 row(s) to plain.json",
    );
    assert_eq!(text(&d, "plain.json"), text(&d, "out.json"));
    // one path reads the datum and its provenance
    assert_eq!(
        answer(&d, &["/a/*[2]/title::", "a=out.json"]),
        "Adventures of Huckleberry Finn"
    );
    assert_eq!(
        answer(
            &d,
            &[
                "/p/*[2]/title/* | %(::source; ::path; ::field)",
                "p=out.prov.json"
            ]
        ),
        "%(source = \"books\"; path = \"/row[4]\"; field = \"title\")"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A SQLite save: the layer is a table of the answer's name and
/// columns in the file beside, each cell the line of the value's
/// provenance. A second table goes into the same two files.
#[test]
fn a_sqlite_save_has_its_layer_as_lines() {
    let d = fixture("sqlite");
    saved(
        &d,
        &["--prov", "--save", "out.db", ROWS, M],
        "saved 2 row(s) to out.db\nsaved the provenance to out.prov.db",
    );
    assert_eq!(
        written(&d),
        ["out.db", "out.prov.db", "out.prov.db.meta.json"]
    );
    holds_the_mounts(&d, "out.prov.db.meta.json", ROWS, "out.prov.db", "out.db");
    assert_eq!(
        answer(&d, &["/a/result/* | %(::title; ::year)", "a=out.db"]),
        "%(title = \"The Adventures of Tom Sawyer\"; year = \"1876\")\n\
         %(title = \"Adventures of Huckleberry Finn\"; year = \"1884\")"
    );
    assert_eq!(
        answer(&d, &["/p/result/* | %(::title; ::year)", "p=out.prov.db"]),
        "%(title = \"?books:/row[3]::title\"; year = \"?books:/row[3]::year\")\n\
         %(title = \"?books:/row[4]::title\"; year = \"?books:/row[4]::year\")"
    );
    saved(
        &d,
        &[
            "--prov",
            "--save",
            "out.db",
            "--as",
            "first",
            "/books/row[1] | %(::title)",
            M,
        ],
        "saved 1 row(s) to out.db\nsaved the provenance to out.prov.db",
    );
    assert_eq!(
        answer(&d, &["/p/first/*::title", "p=out.prov.db"]),
        "?books:/row[1]::title"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The layer's name: `.prov` before the extension, which is what
/// follows the last dot; at the end of a name with no dot, and of a
/// name whose one dot opens it. A layer given a name of its own is
/// saved under it, and its sidecar stands beside that name.
#[test]
fn the_layers_name_is_built_from_the_saved_files() {
    let d = fixture("names");
    saved(
        &d,
        &["--prov", "--save", "plain", ROWS, M],
        "saved 2 row(s) to plain\nsaved the provenance to plain.prov",
    );
    saved(
        &d,
        &["--prov", "--save", ".hidden", ROWS, M],
        "saved 2 row(s) to .hidden\nsaved the provenance to .hidden.prov",
    );
    saved(
        &d,
        &["--prov", "--save", "two.dots.db", ROWS, M],
        "saved 2 row(s) to two.dots.db\nsaved the provenance to two.dots.prov.db",
    );
    saved(
        &d,
        &["--prov=layer.db", "--save", "named.json", ROWS, M],
        "saved 2 row(s) to named.json\nsaved the provenance to layer.db",
    );
    assert_eq!(
        written(&d),
        [
            ".hidden",
            ".hidden.prov",
            ".hidden.prov.meta.json",
            "layer.db",
            "layer.db.meta.json",
            "named.json",
            "plain",
            "plain.prov",
            "plain.prov.meta.json",
            "two.dots.db",
            "two.dots.prov.db",
            "two.dots.prov.db.meta.json",
        ]
    );
    // the named layer has the form its own name says: a table of
    // lines beside an answer saved as JSON
    assert_eq!(
        answer(&d, &["/p/result/*[2]::year", "p=layer.db"]),
        "?books:/row[4]::year"
    );
    // `--prov-meta` names the sidecar elsewhere
    saved(
        &d,
        &[
            "--prov",
            "--prov-meta=run.meta",
            "--save",
            "meta.json",
            ROWS,
            M,
        ],
        "saved 2 row(s) to meta.json\nsaved the provenance to meta.prov.json",
    );
    holds_the_mounts(&d, "run.meta", ROWS, "meta.prov.json", "meta.json");
    assert!(!d.join("meta.prov.json.meta.json").exists());
    let _ = std::fs::remove_dir_all(&d);
}

/// Values, nodes and a reduction saved under the layer: a value has
/// the list of its entries where the value stands, a node its own
/// entry with no field, and a reduced field the entries of what it
/// was reduced from.
#[test]
fn values_nodes_and_reductions_keep_the_shape() {
    let d = fixture("shapes");
    saved(
        &d,
        &["--prov", "--save", "vals.json", "/books/row[4]::title", M],
        "saved 1 row(s) to vals.json\nsaved the provenance to vals.prov.json",
    );
    assert_eq!(
        text(&d, "vals.json"),
        "[\"Adventures of Huckleberry Finn\"]\n"
    );
    assert_eq!(
        text(&d, "vals.prov.json"),
        format!("[[{}]]\n", entry(4, "\"title\""))
    );
    saved(
        &d,
        &["--prov", "--save", "nodes.json", "/books/row[4]", M],
        "saved 1 row(s) to nodes.json\nsaved the provenance to nodes.prov.json",
    );
    assert_eq!(text(&d, "nodes.json"), "[\"/books/row[4]\"]\n");
    assert_eq!(
        text(&d, "nodes.prov.json"),
        format!("[[{}]]\n", entry(4, "null"))
    );
    saved(
        &d,
        &[
            "--prov",
            "--save",
            "agg.json",
            "/books/row @| %(n = count; last = max(--of=::year<int>))",
            M,
        ],
        "saved 1 row(s) to agg.json\nsaved the provenance to agg.prov.json",
    );
    assert_eq!(text(&d, "agg.json"), "[{\"n\": 4, \"last\": 1884}]\n");
    assert_eq!(
        text(&d, "agg.prov.json"),
        format!(
            "[{{\"n\": [{}, {}, {}, {}], \"last\": [{}]}}]\n",
            entry(1, "null"),
            entry(2, "null"),
            entry(3, "null"),
            entry(4, "null"),
            entry(4, "\"year\""),
        )
    );
    // a run that warns says so before the two lines, and saves
    saved(
        &d,
        &[
            "--prov",
            "--save",
            "warn.json",
            "/books/row[4] | %(t = ::title; w = $1)",
            M,
        ],
        "warning UNBOUND_CAPTURE ($1): 1 read of '$1' met a thread on which no match has bound \
         a group, and answered null; a match binds its groups where it keeps or drops a thread, \
         in a step's predicate or after a pipe. Spell it another way: qua man UNBOUND_CAPTURE\n\
         saved 1 row(s) to warn.json\nsaved the provenance to warn.prov.json",
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// What stands in the way of either file is told before anything is
/// written, the answer's file first: a refusal leaves no half of the
/// pair behind.
#[test]
fn a_file_that_stands_is_refused_before_anything_is_written() {
    let d = fixture("taken");
    // the layer's file stands, the answer's does not
    std::fs::write(d.join("out.prov.json"), "[]\n").unwrap();
    refused(
        &d,
        &["--prov", "--save", "out.json", ROWS, M],
        "error REFUSED (save): refused: out.prov.json already exists: --overwrite replaces it",
    );
    assert_eq!(written(&d), ["out.prov.json"]);
    // both stand: the answer's is told
    std::fs::write(d.join("out.json"), "[]\n").unwrap();
    refused(
        &d,
        &["--prov", "--save", "out.json", ROWS, M],
        "error REFUSED (save): refused: out.json already exists: --overwrite replaces it",
    );
    assert_eq!(text(&d, "out.json"), "[]\n");
    assert_eq!(text(&d, "out.prov.json"), "[]\n");
    // a table of the layer's file stands, and the answer's file is
    // not made
    saved(
        &d,
        &["--save", "tab.prov.db", ROWS, M],
        "saved 2 row(s) to tab.prov.db",
    );
    refused(
        &d,
        &["--prov", "--save", "tab.db", ROWS, M],
        "error REFUSED (save): refused: table 'result' already exists in tab.prov.db: --overwrite replaces it, and --as NAME saves beside it",
    );
    assert!(!d.join("tab.db").exists());
    // the table's name is the pair's: another name is saved
    saved(
        &d,
        &["--prov", "--save", "tab.db", "--as", "other", ROWS, M],
        "saved 2 row(s) to tab.db\nsaved the provenance to tab.prov.db",
    );
    refused(
        &d,
        &["--prov", "--save", "tab.db", "--as", "other", ROWS, M],
        "error REFUSED (save): refused: table 'other' already exists in tab.db: --overwrite replaces it, and --as NAME saves beside it",
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// What stands in the layer's place and is no database is in the way
/// as a table of the same name is, and is told before anything is
/// written: a file that is none, a directory. The check ahead passed
/// both as a name not taken, so the answer was written, the run
/// failed on the layer with status 1, and the second try was refused
/// for the half the first had written (the review of 2026-12-17,
/// frontends B12).
#[test]
fn what_is_no_database_is_refused_before_anything_is_written() {
    let d = fixture("no-database");
    std::fs::write(d.join("out.prov.db"), "not a database\n").unwrap();
    for _ in 0..2 {
        let (out, err, ok) = qua(&d, &["--prov", "--save", "out.db", ROWS, M]);
        assert!(!ok && out.is_empty(), "{out}");
        assert!(
            err.starts_with(
                "error REFUSED (save): refused: out.prov.db stands and is no SQLite database to \
                 save into ("
            ),
            "{err}"
        );
        assert_eq!(written(&d), ["out.prov.db"]);
    }
    assert_eq!(text(&d, "out.prov.db"), "not a database\n");
    // the layer's name taken by a directory
    std::fs::create_dir(d.join("dir.prov.db")).unwrap();
    let (out, err, ok) = qua(&d, &["--prov", "--save", "dir.db", ROWS, M]);
    assert!(!ok && out.is_empty(), "{out}");
    assert!(
        err.starts_with(
            "error REFUSED (save): refused: dir.prov.db stands and is no SQLite database to \
             save into ("
        ),
        "{err}"
    );
    assert!(!d.join("dir.db").exists());
    // an empty file is a database with no table: the pair is saved
    std::fs::write(d.join("new.prov.db"), "").unwrap();
    saved(
        &d,
        &["--prov", "--save", "new.db", ROWS, M],
        "saved 2 row(s) to new.db\nsaved the provenance to new.prov.db",
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// What the pair of switches refuses: a save of files, whose layer
/// is not written yet; a layer named as an archive or a directory; a
/// layer named as the saved file itself; and a descriptor for the
/// layer, which has no form beside a save. Nothing is written.
#[test]
fn what_the_save_refuses_under_the_layer() {
    let d = fixture("refused");
    for name in ["out.tar", "out.zip", "outdir/"] {
        refused(
            &d,
            &["--prov", "--save", name, ROWS, M],
            &format!(
                "error REFUSED (save): refused: --save {name}: the provenance of a save of \
                 files is not written yet: \
                 save the files without --prov, or the result as a .json, .csv or .tsv file or \
                 a SQLite table"
            ),
        );
    }
    refused(
        &d,
        &["--prov=layer.zip", "--save", "out.json", ROWS, M],
        "error REFUSED (save): refused: --prov=layer.zip: beside a saved result the provenance \
         layer is saved as the result is, \
         in a .json, .csv or .tsv file or a SQLite table, and this name is an archive's or a \
         directory's",
    );
    refused(
        &d,
        &["--prov=out.json", "--save", "out.json", ROWS, M],
        "error REFUSED (save): refused: --prov=out.json: the provenance layer's file is the \
         saved file itself: name another, or \
         leave the name to the save (--prov alone)",
    );
    let (out, err, ok) = qua(&d, &["--prov-fd=3", "--save", "out.json", ROWS, M]);
    assert!(!ok && out.is_empty(), "{err}");
    assert!(
        err.contains("'--prov-fd <N>' cannot be used with '--save <FILE>'"),
        "{err}"
    );
    assert_eq!(written(&d), [] as [&str; 0]);
    let _ = std::fs::remove_dir_all(&d);
}
