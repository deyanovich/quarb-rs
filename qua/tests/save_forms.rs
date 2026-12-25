//! What a save writes, by the name it is given (spec: Adapters, the
//! paragraph on materialization; the user's ruling of 2026-12-22,
//! L106: "agreed: 1(a) and 2(a)"; the engine's item WI125). `.json`
//! is a JSON document, `.csv` a delimited file in the canonical
//! form, an archive's name or a directory's the result's files, and
//! a name whose extension belongs to no format, or that has none, a
//! SQLite file. A name whose extension belongs to a format that is
//! read and not written, a workbook's among them, is refused with
//! the forms that are written. What stands under the name is not
//! replaced unless the tool is told to, `--overwrite`.
//!
//! Through 0.79 a save under `.csv` or `.xlsx` wrote a SQLite
//! database under that name, which no mount of the name reads back,
//! and a second save to a name that stood was refused with no
//! option that replaces (lang's use case of 2026-12-22).
//!
//! A save's refusal of a name that stands is told under a code,
//! `error REFUSED (save): …`, the words kept (the item WI115).
//!
//! Every text held here is what the tool printed, and every file's
//! content what it wrote, when this was built.

use std::path::{Path, PathBuf};

const POETS: &str = r#"{"poets": [
  {"name": "Homer", "works": "Iliad, Odyssey", "lines": 27803, "share": 0.5},
  {"name": "Hesiod", "works": "Theogony", "lines": 1022, "share": null},
  {"name": "Sappho \"of Lesbos\"", "works": "Fragments", "lines": 650, "share": 1234.5}
]}"#;

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-saveforms-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("poets.json"), POETS).unwrap();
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

/// What a refused run says: nothing is printed, and the status is a
/// failure's.
fn refused(dir: &Path, args: &[&str]) -> String {
    let (out, err, good) = qua(dir, args);
    assert!(!good, "{args:?}: {out}");
    assert_eq!(out, "", "{args:?}");
    err
}

/// The answer of a run that said nothing.
fn quiet(dir: &Path, args: &[&str]) -> String {
    let (out, err, good) = qua(dir, args);
    assert!(good, "{args:?}: {err}");
    assert_eq!(err, "", "{args:?}");
    out
}

fn text(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The files of the directory, by name.
fn written(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n != "poets.json")
        .collect();
    names.sort();
    names
}

/// Whether the file is a SQLite database, by its first bytes.
fn is_database(dir: &Path, name: &str) -> bool {
    std::fs::read(dir.join(name)).is_ok_and(|b| b.starts_with(b"SQLite format 3\0"))
}

const ROWS: &str = "/poets/* | %(::name; ::works; ::lines; ::share)";

/// The delimited file of the three rows, in the canonical form.
const CSV: &str = "name,works,lines,share\n\
                   Homer,\"Iliad, Odyssey\",27803,0.5\n\
                   Hesiod,Theogony,1022,\n\
                   \"Sappho \"\"of Lesbos\"\"\",Fragments,650,1234.5\n";

/// The forms that a save writes, as its refusal names them.
const FORMS: &str = ".json (a JSON document), .csv and .tsv (a delimited file), .tar, .tar.gz, \
                     .tgz and .zip (an archive of files), a name that ends in a slash (a \
                     directory of files), and a name whose extension belongs to no format, or \
                     that has none (a SQLite database)";

/// A save under a name that ends in `.csv` writes a delimited file,
/// where it wrote a SQLite database under that name: a header of
/// the records' fields, a row a record, a cell quoted where it
/// holds the comma or a quote, a null an empty cell. It reads back
/// under its name as what was saved.
#[test]
fn a_csv_name_writes_a_delimited_file() {
    let d = scratch("csv");
    saved(
        &d,
        &["--save", "out.csv", ROWS, "poets.json"],
        "saved 3 row(s) to out.csv",
    );
    assert_eq!(text(&d, "out.csv"), CSV);
    assert!(!is_database(&d, "out.csv"));
    // it reads back as it was saved
    assert_eq!(
        quiet(&d, &["/row | ::works", "out.csv"]),
        "Iliad, Odyssey\nTheogony\nFragments"
    );
    assert_eq!(
        quiet(&d, &["/row[3] | ::name", "out.csv"]),
        "Sappho \"of Lesbos\""
    );
    assert_eq!(quiet(&d, &["/row::lines @| sum", "out.csv"]), "29475");
    // the extension in any case, as a mount reads it
    saved(
        &d,
        &["--save", "OUT2.CSV", ROWS, "poets.json"],
        "saved 3 row(s) to OUT2.CSV",
    );
    assert_eq!(text(&d, "OUT2.CSV"), CSV);
    // values that are no records stand in one column, `value`
    saved(
        &d,
        &["--save", "names.csv", "/poets/*::name", "poets.json"],
        "saved 3 row(s) to names.csv",
    );
    assert_eq!(
        text(&d, "names.csv"),
        "value\nHomer\nHesiod\n\"Sappho \"\"of Lesbos\"\"\"\n"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The saved file is the canonical form, a comma between cells and
/// a point in a number, under every output locale: the same bytes
/// under German, whose own delimited output takes a semicolon and
/// a decimal comma.
#[test]
fn a_saved_csv_is_canonical_under_every_locale() {
    let d = scratch("locale");
    saved(
        &d,
        &["--locale", "de", "--save", "de.csv", ROWS, "poets.json"],
        "saved 3 row(s) to de.csv",
    );
    assert_eq!(text(&d, "de.csv"), CSV);
    // (what the locale prints, beside it)
    let (out, _, good) = qua(&d, &["--locale", "de", "--csv", ROWS, "poets.json"]);
    assert!(good);
    assert_eq!(
        out,
        "name;works;lines;share\n\
         Homer;Iliad, Odyssey;27803;0,5\n\
         Hesiod;Theogony;1022;\n\
         \"Sappho \"\"of Lesbos\"\"\";Fragments;650;1234,5"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `.tsv` is written the same with a tab, which the writer has (the
/// specification names `.csv` alone), and reads back.
#[test]
fn a_tsv_name_writes_the_same_with_a_tab() {
    let d = scratch("tsv");
    saved(
        &d,
        &["--save", "out.tsv", ROWS, "poets.json"],
        "saved 3 row(s) to out.tsv",
    );
    assert_eq!(
        text(&d, "out.tsv"),
        "name\tworks\tlines\tshare\n\
         Homer\tIliad, Odyssey\t27803\t0.5\n\
         Hesiod\tTheogony\t1022\t\n\
         \"Sappho \"\"of Lesbos\"\"\"\tFragments\t650\t1234.5\n"
    );
    assert_eq!(
        quiet(&d, &["/row | ::works", "out.tsv"]),
        "Iliad, Odyssey\nTheogony\nFragments"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A name whose extension belongs to a format that is read and not
/// written is refused, with the forms that a save writes: a
/// workbook's, and every other that the engine reads by extension.
/// Each wrote a SQLite database that no mount of the name read
/// back. Nothing is written, and the refusal comes before a source
/// is opened: the source named here is not there.
#[test]
fn a_name_of_a_format_that_is_not_written_is_refused() {
    let d = scratch("unwritten");
    assert_eq!(
        refused(&d, &["--save", "out.xlsx", ROWS, "nosuch.json"]),
        format!(
            "error REFUSED (save): refused: --save out.xlsx: a .xlsx file is read and not \
             written; a save writes {FORMS}"
        )
    );
    for name in [
        "out.txt",
        "out.yaml",
        "out.xml",
        "out.md",
        "out.jsonl",
        "out.duckdb",
        "out.docx",
        "out.pdf",
        "out.py",
        "out.7z",
        "out.gz",
        "OUT.XLSX",
    ] {
        let said = refused(&d, &["--save", name, ROWS, "poets.json"]);
        let ext = name.rsplit('.').next().unwrap().to_ascii_lowercase();
        assert!(
            said.starts_with(&format!(
                "error REFUSED (save): refused: --save {name}: a .{ext} file is read and not \
                 written; a save writes "
            )),
            "{name}: {said}"
        );
    }
    assert_eq!(written(&d), [] as [&str; 0]);
    let _ = std::fs::remove_dir_all(&d);
}

/// A name whose extension belongs to no format, or that has none,
/// is a SQLite file, as before: a table of the rows, under the name
/// `--as` gives.
#[test]
fn a_name_of_no_format_is_a_database() {
    let d = scratch("database");
    for name in ["out", "o.xyz", "out.db", "out.sqlite", ".hidden"] {
        saved(
            &d,
            &["--save", name, ROWS, "poets.json"],
            &format!("saved 3 row(s) to {name}"),
        );
        assert!(is_database(&d, name), "{name}");
    }
    assert_eq!(
        quiet(&d, &["/result/*::name", "out.db"]),
        "Homer\nHesiod\nSappho \"of Lesbos\""
    );
    let _ = std::fs::remove_dir_all(&d);
}

const FILES: &str = "/poets/* | ::works | file(::name ++ '.txt')";

/// What stands under the name is not replaced unless the tool is
/// told to: a file, an archive or a directory that exists, and in a
/// SQLite file a table of the same name, refuse the save, under the
/// code REFUSED at the save. It printed "Error: out.json already
/// exists (refusing to overwrite)".
#[test]
fn a_name_that_stands_is_refused() {
    let d = scratch("stands");
    for (name, query, said) in [
        ("out.json", ROWS, "saved 3 row(s) to out.json"),
        ("out.csv", ROWS, "saved 3 row(s) to out.csv"),
        ("out.zip", FILES, "saved 3 file(s) to out.zip"),
        ("out/", FILES, "saved 3 file(s) to out/"),
        ("out.db", ROWS, "saved 3 row(s) to out.db"),
    ] {
        saved(&d, &["--save", name, query, "poets.json"], said);
    }
    for (name, query) in [
        ("out.json", ROWS),
        ("out.csv", ROWS),
        ("out.zip", FILES),
        ("out/", FILES),
    ] {
        // (the line names the option that lets the save through; a
        // directory is never replaced, and its line says so, L113)
        let said = if name.ends_with('/') {
            directory_stands(name)
        } else {
            format!("error REFUSED (save): refused: {name} already exists: --overwrite replaces it")
        };
        assert_eq!(refused(&d, &["--save", name, query, "poets.json"]), said);
    }
    assert_eq!(
        refused(&d, &["--save", "out.db", ROWS, "poets.json"]),
        "error REFUSED (save): refused: table 'result' already exists in out.db: --overwrite replaces it, and --as NAME saves beside it"
    );
    // another table of the same file is saved beside it
    saved(
        &d,
        &[
            "--save",
            "out.db",
            "--as",
            "names",
            "/poets/*::name",
            "poets.json",
        ],
        "saved 3 row(s) to out.db",
    );
    let _ = std::fs::remove_dir_all(&d);
}

const ONE: &str = "/poets/*[1] | %(::name; ::works; ::lines; ::share)";

/// `--overwrite` replaces what stands under the name: the file, the
/// archive, the directory, and in a SQLite file the table that
/// `--as` names, the rest of the database standing.
#[test]
fn overwrite_replaces_what_stands_under_the_name() {
    let d = scratch("overwrite");
    // a JSON document and a delimited file
    for name in ["out.json", "out.csv"] {
        saved(
            &d,
            &["--save", name, ROWS, "poets.json"],
            &format!("saved 3 row(s) to {name}"),
        );
        saved(
            &d,
            &["--save", name, "--overwrite", ONE, "poets.json"],
            &format!("saved 1 row(s) to {name}"),
        );
    }
    assert_eq!(
        text(&d, "out.json"),
        "[{\"name\": \"Homer\", \"works\": \"Iliad, Odyssey\", \"lines\": 27803, \"share\": 0.5}]\n"
    );
    assert_eq!(
        text(&d, "out.csv"),
        "name,works,lines,share\nHomer,\"Iliad, Odyssey\",27803,0.5\n"
    );
    // an archive
    saved(
        &d,
        &["--save", "out.zip", FILES, "poets.json"],
        "saved 3 file(s) to out.zip",
    );
    saved(
        &d,
        &[
            "--save",
            "out.zip",
            "--overwrite",
            "/poets/*[1] | ::works | file(::name ++ '.txt')",
            "poets.json",
        ],
        "saved 1 file(s) to out.zip",
    );
    assert_eq!(quiet(&d, &["/* | :name", "out.zip"]), "Homer.txt");
    // a directory is never replaced: the option refuses it as a
    // save without the option does, and what stands in it stands
    // (the user's ruling of 2026-12-23 on L113; the option took the
    // directory away whole, a file put there by hand with it)
    saved(
        &d,
        &["--save", "out/", FILES, "poets.json"],
        "saved 3 file(s) to out/",
    );
    std::fs::write(d.join("out/by-hand.txt"), "kept").unwrap();
    assert_eq!(
        refused(
            &d,
            &[
                "--save",
                "out/",
                "--overwrite",
                "/poets/*[1] | ::works | file(::name ++ '.txt')",
                "poets.json",
            ]
        ),
        directory_stands("out/")
    );
    assert_eq!(written(&d.join("out")).len(), 4);
    assert_eq!(text(&d, "out/by-hand.txt"), "kept");
    // a table: the one that `--as` names, the other standing
    saved(
        &d,
        &["--save", "out.db", ROWS, "poets.json"],
        "saved 3 row(s) to out.db",
    );
    saved(
        &d,
        &[
            "--save",
            "out.db",
            "--as",
            "names",
            "/poets/*::name",
            "poets.json",
        ],
        "saved 3 row(s) to out.db",
    );
    saved(
        &d,
        &["--save", "out.db", "--overwrite", ONE, "poets.json"],
        "saved 1 row(s) to out.db",
    );
    assert_eq!(quiet(&d, &["/result/*::name", "out.db"]), "Homer");
    assert_eq!(
        quiet(&d, &["/names/*::value", "out.db"]),
        "Homer\nHesiod\nSappho \"of Lesbos\""
    );
    // with nothing under the name it saves as any save does
    saved(
        &d,
        &["--save", "new.csv", "--overwrite", ONE, "poets.json"],
        "saved 1 row(s) to new.csv",
    );
    assert_eq!(
        text(&d, "new.csv"),
        "name,works,lines,share\nHomer,\"Iliad, Odyssey\",27803,0.5\n"
    );
    // the option is the save's: alone it is refused
    let (out, err, good) = qua(&d, &["--overwrite", ONE, "poets.json"]);
    assert!(!good && out.is_empty(), "{out}");
    assert!(err.contains("--save <FILE>"), "{err}");
    let _ = std::fs::remove_dir_all(&d);
}

/// The line of a directory that stands under a save's name, with
/// `--overwrite` as without it.
fn directory_stands(name: &str) -> String {
    format!(
        "error REFUSED (save): refused: {name} is a directory, and a directory is never \
         replaced: --overwrite replaces a file, an archive or a table; take the directory \
         away to save there"
    )
}

/// `--overwrite` never replaces a directory: the directory the
/// command runs in, a link to a directory, and a directory under a
/// name that asks for one file, each refused in the same words and
/// left as it stands.
#[test]
fn overwrite_never_replaces_a_directory() {
    let d = scratch("here");
    assert_eq!(
        refused(&d, &["--save", "./", "--overwrite", FILES, "poets.json"]),
        directory_stands("./")
    );
    assert_eq!(text(&d, "poets.json"), POETS);
    #[cfg(unix)]
    {
        saved(
            &d,
            &["--save", "out/", FILES, "poets.json"],
            "saved 3 file(s) to out/",
        );
        std::os::unix::fs::symlink(d.join("out"), d.join("link")).unwrap();
        assert_eq!(
            refused(&d, &["--save", "link/", "--overwrite", FILES, "poets.json"]),
            directory_stands("link/")
        );
        assert_eq!(written(&d.join("out")).len(), 3);
    }
    // a directory where one file is asked for
    std::fs::create_dir(d.join("rows.json")).unwrap();
    for option in [&[][..], &["--overwrite"][..]] {
        let mut args = vec!["--save", "rows.json"];
        args.extend(option);
        args.extend([ROWS, "poets.json"]);
        assert_eq!(refused(&d, &args), directory_stands("rows.json"));
    }
    assert!(d.join("rows.json").is_dir());
    let _ = std::fs::remove_dir_all(&d);
}

/// The provenance layer that a save writes beside the answer
/// follows the same rules: it is saved in the form the answer is
/// saved in, a delimited file beside a delimited file, each cell
/// the provenance of the cell in its place; a name that stands is
/// refused for either file; and `--overwrite` replaces the pair.
#[test]
fn the_layer_beside_a_save_follows_the_same_rules() {
    let d = scratch("layer");
    saved(
        &d,
        &["--prov", "--save", "out.csv", ROWS, "poets.json"],
        "saved 3 row(s) to out.csv\nsaved the provenance to out.prov.csv",
    );
    assert_eq!(text(&d, "out.csv"), CSV);
    assert_eq!(
        text(&d, "out.prov.csv"),
        "name,works,lines,share\n\
         ?poets:/poets/1::name,\
         ?poets:/poets/1::works,\
         ?poets:/poets/1::lines,\
         ?poets:/poets/1::share\n\
         ?poets:/poets/2::name,\
         ?poets:/poets/2::works,\
         ?poets:/poets/2::lines,\
         ?poets:/poets/2::share\n\
         ?poets:/poets/3::name,\
         ?poets:/poets/3::works,\
         ?poets:/poets/3::lines,\
         ?poets:/poets/3::share\n"
    );
    // the pair stands: either file refuses a second save
    assert_eq!(
        refused(&d, &["--prov", "--save", "out.csv", ONE, "poets.json"]),
        "error REFUSED (save): refused: out.csv already exists: --overwrite replaces it"
    );
    // told to, the save replaces both
    saved(
        &d,
        &[
            "--prov",
            "--save",
            "out.csv",
            "--overwrite",
            ONE,
            "poets.json",
        ],
        "saved 1 row(s) to out.csv\nsaved the provenance to out.prov.csv",
    );
    assert_eq!(
        text(&d, "out.csv"),
        "name,works,lines,share\nHomer,\"Iliad, Odyssey\",27803,0.5\n"
    );
    assert_eq!(
        text(&d, "out.prov.csv"),
        "name,works,lines,share\n\
         ?poets:/poets/1::name,\
         ?poets:/poets/1::works,\
         ?poets:/poets/1::lines,\
         ?poets:/poets/1::share\n"
    );
    // a layer's own name follows the forms too
    assert_eq!(
        refused(
            &d,
            &[
                "--prov=layer.xlsx",
                "--save",
                "new.json",
                ROWS,
                "poets.json"
            ]
        ),
        format!(
            "error REFUSED (save): refused: --prov=layer.xlsx: a .xlsx file is read and not \
             written; a save writes {FORMS}"
        )
    );
    assert!(!d.join("new.json").exists());
    let _ = std::fs::remove_dir_all(&d);
}

/// `--overwrite` does not replace an answer and leave an older
/// layer beside it: a save that writes no layer there is refused
/// while one stands, and nothing is written.
#[test]
fn overwrite_leaves_no_older_layer_beside_the_answer() {
    let d = scratch("stale");
    saved(
        &d,
        &["--prov", "--save", "out.json", ROWS, "poets.json"],
        "saved 3 row(s) to out.json\nsaved the provenance to out.prov.json",
    );
    let (answer, layer) = (text(&d, "out.json"), text(&d, "out.prov.json"));
    assert_eq!(
        refused(
            &d,
            &["--save", "out.json", "--overwrite", ONE, "poets.json"]
        ),
        "error REFUSED (save): refused: --save out.json --overwrite: out.prov.json is the \
         provenance of the result that is saved there, and would be left beside one that it \
         does not describe; save the new result's provenance in its place (--prov), or take \
         the file away"
    );
    assert_eq!(text(&d, "out.json"), answer);
    assert_eq!(text(&d, "out.prov.json"), layer);
    // a table's layer is the table of its name in the layer's file
    saved(
        &d,
        &["--prov", "--save", "tab.db", ROWS, "poets.json"],
        "saved 3 row(s) to tab.db\nsaved the provenance to tab.prov.db",
    );
    assert_eq!(
        refused(&d, &["--save", "tab.db", "--overwrite", ONE, "poets.json"]),
        "error REFUSED (save): refused: --save tab.db --overwrite: the table 'result' of \
         tab.prov.db is the provenance of the table that is saved there, and would be left \
         beside one that it does not describe; save the new result's provenance in its place \
         (--prov), or take that table away"
    );
    // another table of the file has no layer there, and is replaced
    saved(
        &d,
        &[
            "--save",
            "tab.db",
            "--as",
            "names",
            "/poets/*::name",
            "poets.json",
        ],
        "saved 3 row(s) to tab.db",
    );
    saved(
        &d,
        &[
            "--save",
            "tab.db",
            "--as",
            "names",
            "--overwrite",
            "/poets/*[1]::name",
            "poets.json",
        ],
        "saved 1 row(s) to tab.db",
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A save's other refusals are told under the same code, REFUSED at
/// the save, the words kept: a record that is no file, a save of
/// files under the layer, a layer named as an archive or as the
/// saved file itself. They printed with no code, "Error: --save
/// out.zip: result 1 is a record without the field 'path': …".
#[test]
fn a_saves_other_refusals_bear_the_code() {
    let d = scratch("others");
    assert_eq!(
        refused(&d, &["--save", "out.zip", ROWS, "poets.json"]),
        "error REFUSED (save): refused: --save out.zip: result 1 is a record without the field \
         'path': a file is a record with the fields 'path' and 'content' ('| file(PATH)' makes \
         one)"
    );
    assert_eq!(
        refused(&d, &["--prov", "--save", "out.zip", FILES, "poets.json"]),
        "error REFUSED (save): refused: --save out.zip: the provenance of a save of files is not \
         written yet: save the files without --prov, or the result as a .json, .csv or .tsv \
         file or a SQLite table"
    );
    assert_eq!(
        refused(
            &d,
            &["--prov=layer.zip", "--save", "out.json", ROWS, "poets.json"]
        ),
        "error REFUSED (save): refused: --prov=layer.zip: beside a saved result the provenance \
         layer is saved as the result is, in a .json, .csv or .tsv file or a SQLite table, and \
         this name is an archive's or a directory's"
    );
    assert_eq!(
        refused(
            &d,
            &["--prov=out.json", "--save", "out.json", ROWS, "poets.json"]
        ),
        "error REFUSED (save): refused: --prov=out.json: the provenance layer's file is the \
         saved file itself: name another, or leave the name to the save (--prov alone)"
    );
    assert_eq!(written(&d), [] as [&str; 0]);
    let _ = std::fs::remove_dir_all(&d);
}
