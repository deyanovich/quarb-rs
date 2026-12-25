//! Finding 17: the session's door opens what the command line
//! opens — the `lines:` and `web:` readers, a `.quarb` query file
//! reflected as a query arbor, and the kaiv family by extension.

use std::io::Write;
use std::path::Path;

use quarb_session::doc::{Doc, Options};

fn fixture() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-session-doors-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("site")).unwrap();
    std::fs::write(dir.join("lines.txt"), "alpha\nbeta\ngamma\n").unwrap();
    std::fs::write(dir.join("q.quarb"), "/books/*[::year > 1900]::title\n").unwrap();
    std::fs::write(
        dir.join("servers.kaiv"),
        ".!kaiv 1\n/@servers+:=host=a|port=1\n/@servers+:=host=b|port=2\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("site/index.html"),
        "<html><head><title>Home</title></head><body><h1>Home</h1><p>Welcome.</p></body></html>",
    )
    .unwrap();
    let mut z = zip::ZipWriter::new(std::fs::File::create(dir.join("site.zip")).unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    z.start_file("a.html", opts).unwrap();
    z.write_all(b"<html><body><h1>A</h1><p>Hi.</p></body></html>")
        .unwrap();
    z.finish().unwrap();
    dir
}

fn count(doc: &Doc, q: &str) -> String {
    let Doc::Boxed(a, _, _) = doc else {
        panic!("a boxed door");
    };
    match quarb::run(q, a).unwrap() {
        quarb::QueryResult::Values(vs) => vs[0].to_string(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_session_opens_lines_web_and_query_files() {
    let dir = fixture();
    let open = |spec: String| Doc::open(Path::new(&spec), &Options::default()).unwrap();
    let lines = open(format!("lines:{}", dir.join("lines.txt").display()));
    assert_eq!(count(&lines, "/* @| count"), "3");
    let site = open(format!("web:{}", dir.join("site").display()));
    assert_eq!(count(&site, "//page @| count"), "1");
    let archive = open(format!("web:{}", dir.join("site.zip").display()));
    assert_eq!(count(&archive, "//page @| count"), "1");
    let servers = open(dir.join("servers.kaiv").display().to_string());
    assert_eq!(count(&servers, "/@servers/* @| count"), "2");
    let query = open(dir.join("q.quarb").display().to_string());
    assert_eq!(count(&query, "//* @| count"), count(&query, "//* @| count"));
    assert_ne!(count(&query, "//* @| count"), "0");
    // A site store opens through the same door as on the command
    // line; a database that is not one is refused naming the store.
    let err = Doc::open(
        Path::new(&format!("web:{}", dir.join("site.db").display())),
        &Options::default(),
    )
    .err()
    .map(|e| e.to_string())
    .unwrap_or_default();
    assert!(err.contains("site store"), "{err}");
}

/// `graft=json2` on a source a host hands over (ruling 2026-11-17),
/// as the native opener reads `?graft=json2`: an archive's JSON
/// members graft with their scalars as properties; a word that
/// names no property reading and a source that grafts nothing are
/// refused by name.
#[cfg(feature = "archives")]
#[test]
fn a_handed_archive_takes_the_graft_option() {
    use quarb_session::Source;
    use std::io::Write as _;
    let mut bytes = Vec::new();
    {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut bytes));
        let opts = zip::write::SimpleFileOptions::default();
        z.start_file("order.json", opts).unwrap();
        z.write_all(br#"{"total": 31, "ship": {"city": "Lyon"}}"#)
            .unwrap();
        z.finish().unwrap();
    }
    let read = |format: &str, text: Option<&str>, bytes: Option<&[u8]>, options: &str| {
        Doc::read(&Source {
            format,
            text,
            bytes,
            options,
            url: None,
            files: &[],
        })
    };
    // the default reading: a scalar is a child node
    let plain = read("zip", None, Some(&bytes), "").unwrap();
    assert_eq!(count(&plain, "/order.json/* @| count"), "2");
    // json2: the structural children alone, the scalars properties
    let held = read("zip", None, Some(&bytes), "graft=json2").unwrap();
    assert_eq!(count(&held, "/order.json/* @| count"), "1");
    assert_eq!(count(&held, "/order.json::total"), "31");
    assert_eq!(count(&held, "/order.json/ship::city"), "Lyon");
    // `format=NOTATION` declares every member, as on a native mount
    // (`shelf.zip?format=json`): a member whose name says nothing
    // opens as the notation, and the source stays the archive. (It
    // was read as the notation itself, "json is a text format: hand
    // its text over". The review of 2026-12-17, frontends W3.)
    let mut plain_named = Vec::new();
    {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut plain_named));
        let opts = zip::write::SimpleFileOptions::default();
        z.start_file("lines.dat", opts).unwrap();
        z.write_all(br#"[1, 2, 3]"#).unwrap();
        z.finish().unwrap();
    }
    let closed = read("zip", None, Some(&plain_named), "").unwrap();
    assert_eq!(count(&closed, "/lines.dat/* @| count"), "0");
    let declared = read("zip", None, Some(&plain_named), "format=json").unwrap();
    assert_eq!(count(&declared, "/lines.dat/* @| count"), "3");
    assert_eq!(count(&declared, "/lines.dat/*:: @| sum"), "6");
    // refusals
    let refused = |r: anyhow::Result<Doc>| format!("{:#}", r.err().expect("refused"));
    let e = refused(read("zip", None, Some(&bytes), "graft=json3"));
    assert!(
        e.contains("\"json3\" names no reading a graft takes (one of json2, yaml2, toml2)"),
        "{e}"
    );
    let e = refused(read("json", Some(r#"{"k": 1}"#), None, "graft=json2"));
    assert!(
        e.contains("this source is read as json: read it under the property reading"),
        "{e}"
    );
}

/// `references=STANDARD` on a source a host hands over, as the
/// native opener takes it on every text mount (`?references=cmos`):
/// the reference list lowered to `bib` nodes. The browser's reader
/// did not know the option, so a text source under it was refused
/// as "unknown option". (The review of 2026-12-17, frontends W3.)
#[test]
fn a_handed_text_takes_the_references_option() {
    use quarb_session::Source;
    const REFS: &str = "# Sources\n\nThe frame is Tolstoy [1]; the war is Homer [2].\n\n\
                        ## References\n\n\
                        1. Tolstoy, Leo. War and Peace. Moscow: T. Ris, 1869.\n\
                        2. Homer. The Iliad. Translated by Samuel Butler. London: Longmans, 1898.\n";
    let read = |format: &str, text: &str, options: &str| {
        Doc::read(&Source {
            format,
            text: Some(text),
            bytes: None,
            options,
            url: None,
            files: &[],
        })
    };
    let years = |doc: &Doc| -> Vec<String> {
        let answer = match doc {
            Doc::Boxed(a, _, _) => quarb::run("//bib::year", a),
            Doc::Text(m) => quarb::run("//bib::year", m),
            _ => panic!("a text"),
        };
        match answer.unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
            other => panic!("{other:?}"),
        }
    };
    // without the option the list is prose, and no entry stands
    assert!(years(&read("text-md", REFS, "").unwrap()).is_empty());
    // the text level and the corpus reading (the literary one reads
    // no Markdown)
    for format in ["text-md", "corpus-md"] {
        let doc = read(format, REFS, "references=cmos").unwrap();
        assert_eq!(years(&doc), ["1869", "1898"], "{format}");
    }
    // refusals: a standard this build does not read, and a source
    // that is no text
    let refused = |r: anyhow::Result<Doc>| format!("{:#}", r.err().expect("refused"));
    let e = refused(read("text-md", REFS, "references=nosuch"));
    assert!(
        e.contains(r#"unknown standard "nosuch" for references="#),
        "{e}"
    );
    let e = refused(read("json", r#"{"k": 1}"#, "references=cmos"));
    assert!(
        e.contains(
            "\"references=cmos\" is an option of the text readings (text:, corpus:, lit:, \
             koine:), and this source is read as json"
        ),
        "{e}"
    );
}

/// `crosslinks=LABELS` on a database a host hands over, as the
/// native opener takes it (`shop.db?crosslinks=author`): the
/// references of those labels held in memory. The browser's reader
/// did not know the option. A label no reference carries, an empty
/// list and a source that is no database are refused in the native
/// words. (The review of 2026-12-17, frontends W3.)
#[cfg(feature = "sqlite")]
#[test]
fn a_handed_database_takes_the_crosslinks_option() {
    use quarb_session::Source;
    let db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE authors (id INTEGER PRIMARY KEY, name TEXT);
         CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT,
                             author_id INTEGER REFERENCES authors(id));
         INSERT INTO authors VALUES (1, 'Austen'), (2, 'Goethe');
         INSERT INTO books VALUES (1, 'Emma', 1), (2, 'Faust', 2), (3, 'Persuasion', 1);",
    )
    .unwrap();
    let bytes = db.serialize(rusqlite::MAIN_DB).unwrap().to_vec();
    let read = |options: &str| {
        Doc::read(&Source {
            format: "sqlite",
            text: None,
            bytes: Some(&bytes),
            options,
            url: None,
            files: &[],
        })
    };
    let books_of_austen = |doc: &Doc| -> String {
        let q = "/authors/*[::name = \"Austen\"]<-author @| count";
        let answer = match doc {
            Doc::Sqlite(a) => quarb::run(q, a),
            Doc::Boxed(a, _, _) => quarb::run(q, a),
            _ => panic!("a database"),
        };
        match answer.unwrap() {
            quarb::QueryResult::Values(vs) => vs[0].to_string(),
            other => panic!("{other:?}"),
        }
    };
    // the answer is the same with the references held and without
    assert_eq!(books_of_austen(&read("").unwrap()), "2");
    assert_eq!(books_of_austen(&read("crosslinks=author").unwrap()), "2");
    let refused = |r: anyhow::Result<Doc>| format!("{:#}", r.err().expect("refused"));
    let e = refused(read("crosslinks=nosuch"));
    assert!(
        e.contains(
            "crosslinks=\"nosuch\": no reference of this database is labelled \"nosuch\" \
             (its labels: author)"
        ),
        "{e}"
    );
    let e = refused(read("crosslinks="));
    assert!(
        e.contains("crosslinks= names the references to hold in memory by their labels"),
        "{e}"
    );
    let e = refused(Doc::read(&Source {
        format: "json",
        text: Some(r#"{"k": 1}"#),
        bytes: None,
        options: "crosslinks=author",
        url: None,
        files: &[],
    }));
    assert!(
        e.contains(
            "crosslinks= holds the named references of a database in memory; this source \
             declares none"
        ),
        "{e}"
    );
}

/// `headerrow=N` on a tabular source a host hands over, as the
/// native opener takes it (`titled.csv?headerrow=3`; the user's
/// ruling of 2026-12-22, L107): the row that holds the header, a
/// delimited file's line or a row of every sheet of a workbook. The
/// browser's reader did not know the option. A value that it does
/// not take, and a source that has no header's row, are the mount
/// string's own fault, told under SYNTAX at the mount; a line past
/// the file's last is what the reading shows, and has no code of
/// the engine's (the host tells it under SOURCE_NOT_OPENED).
#[test]
fn a_handed_table_takes_the_header_row_option() {
    use quarb_session::Source;
    const TITLED: &str = "Catalogue of scrolls\n\nTitle,Author\nIliad,Homer\nTheogony,Hesiod\n";
    let read = |format: &str, text: &str, options: &str| {
        Doc::read(&Source {
            format,
            text: Some(text),
            bytes: None,
            options,
            url: None,
            files: &[],
        })
    };
    let titles = |doc: &Doc| -> Vec<String> {
        let Doc::Boxed(a, _, _) = doc else {
            panic!("a boxed door");
        };
        match quarb::run("/row::Title", a).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
            other => panic!("{other:?}"),
        }
    };
    // the header on the file's third line; without the option the
    // title above it is the header, and no column is named Title
    assert_eq!(
        titles(&read("csv", TITLED, "headerrow=3").unwrap()),
        ["Iliad", "Theogony"]
    );
    assert_ne!(
        titles(&read("csv", TITLED, "").unwrap()),
        ["Iliad", "Theogony"]
    );
    let told = |r: anyhow::Result<Doc>| {
        let e = r.err().expect("refused");
        (quarb::diagnostic::told(e.as_ref()), format!("{e:#}"))
    };
    // a value that the option does not take, and the key alone
    for options in ["headerrow=0", "headerrow=three", "headerrow"] {
        assert_eq!(
            told(read("csv", TITLED, options)).0.as_deref(),
            Some(
                "error SYNTAX (mount): parse error: headerrow= takes the number of the row that \
                 holds the header, counted from one, as in ?headerrow=3"
            ),
            "{options}"
        );
    }
    // a source that has no header's row
    assert_eq!(
        told(read("json", r#"{"k": 1}"#, "headerrow=2"))
            .0
            .as_deref(),
        Some(
            "error SYNTAX (mount): parse error: headerrow= names the row that holds the header \
             of a tabular source (a delimited file's line, a row of every sheet of a workbook); \
             this source is read as json and has none"
        )
    );
    // another option that the source's kind does not take, and an
    // option that is not known: the same code
    for (options, opens) in [
        (
            "delimiter=semicolon",
            "error SYNTAX (mount): parse error: \"delimiter=semicolon\" is a CSV option",
        ),
        (
            "nosuch=1",
            "error SYNTAX (mount): parse error: unknown option 'nosuch=' — a source here takes \
             format=, graft=, delimiter=, decimal=, null=, headerrow=, ",
        ),
    ] {
        let (line, _) = told(read("json", r#"{"k": 1}"#, options));
        assert!(
            line.as_deref().is_some_and(|l| l.starts_with(opens)),
            "{options}: {line:?}"
        );
    }
    // a line past the file's last: what the reading shows
    let (line, words) = told(read("csv", TITLED, "headerrow=9"));
    assert_eq!(line, None, "{words}");
    assert!(
        words.contains("headerrow=9: the file has 5 lines"),
        "{words}"
    );
}

/// A workbook a host hands over takes the option too: its headers
/// on the row named, of every sheet.
#[cfg(feature = "xlsx")]
#[test]
fn a_handed_workbook_takes_the_header_row_option() {
    use quarb_session::Source;
    let bytes = include_bytes!("../../qua/tests/fixtures/ledger.xlsx");
    let count = |options: &str, rows: &str| -> i64 {
        let doc = Doc::read(&Source {
            format: "xlsx",
            text: None,
            bytes: Some(bytes),
            options,
            url: None,
            files: &[],
        })
        .unwrap();
        let Doc::Boxed(a, _, _) = &doc else {
            panic!("a boxed door");
        };
        match quarb::run(&format!("{rows} @| count"), a).unwrap() {
            quarb::QueryResult::Values(vs) => vs[0].to_string().parse().unwrap(),
            other => panic!("{other:?}"),
        }
    };
    let rows = |options: &str| count(options, "/scrolls/*");
    // the first row is the header where none is named; named, the
    // second is, and the sheet has a row less
    assert_eq!(rows("headerrow=1"), rows(""));
    assert_eq!(rows("headerrow=2"), rows("") - 1);
    // under a root that names the sheet the row is that sheet's
    // alone, the two options in either order
    assert_eq!(count("root=scrolls&headerrow=2", "/*"), rows("headerrow=2"));
    assert_eq!(
        count("headerrow=2&root=/scrolls", "/*"),
        rows("headerrow=2")
    );
}

/// A Word file built here: one paragraph a line.
#[cfg(all(feature = "archives", feature = "docx"))]
fn word_file(lines: &[&str]) -> Vec<u8> {
    let ns = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
    let body: String = lines
        .iter()
        .map(|line| format!("<w:p><w:r><w:t>{line}</w:t></w:r></w:p>"))
        .collect();
    let document =
        format!("<?xml version=\"1.0\"?><w:document {ns}><w:body>{body}</w:body></w:document>");
    let mut bytes = Vec::new();
    {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut bytes));
        z.start_file(
            "word/document.xml",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        z.write_all(document.as_bytes()).unwrap();
        z.finish().unwrap();
    }
    bytes
}

/// A reading over an archive that a host hands over as bytes,
/// `text-zip`, reads the archive's members as the native opener
/// reads `text:forms.zip` (the user's ruling of 2026-12-21 on L26,
/// "(a)"): the members as the archive lists them, a Word file and a
/// Markdown file each read at the text level, a member that the
/// reading does not take a leaf. The same counts and the same digest
/// of the whole as the native door over the same bytes. (The page
/// handed the archive over as a text, and its bytes were read as
/// plain prose.)
#[cfg(all(feature = "archives", feature = "docx"))]
#[test]
fn a_reading_over_a_handed_archive_reads_its_members() {
    use quarb_session::Source;
    let mut bytes = Vec::new();
    {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut bytes));
        let opts = zip::write::SimpleFileOptions::default();
        z.start_file("forms/iliad.docx", opts).unwrap();
        z.write_all(&word_file(&["Sing, goddess, the wrath.", "Of Achilles."]))
            .unwrap();
        z.start_file("forms/odyssey.docx", opts).unwrap();
        z.write_all(&word_file(&["Tell me, O Muse."])).unwrap();
        z.start_file("notes.md", opts).unwrap();
        z.write_all(b"# Notes\n\nA line.\n").unwrap();
        z.start_file("keepers.csv", opts).unwrap();
        z.write_all(b"name\nHoratio\n").unwrap();
        z.finish().unwrap();
    }
    let dir = std::env::temp_dir().join(format!("quarb-session-textzip-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("forms.zip"), &bytes).unwrap();
    let handed = |format: &str| {
        Doc::read(&Source {
            format,
            text: None,
            bytes: Some(&bytes),
            options: "",
            url: None,
            files: &[],
        })
        .unwrap()
    };
    let native = |reading: &str| {
        let spec = format!("{reading}:{}", dir.join("forms.zip").display());
        Doc::open(Path::new(&spec), &Options::default()).unwrap()
    };
    for (format, reading) in [("text-zip", "text"), ("corpus-zip", "corpus")] {
        let (session, opener) = (handed(format), native(reading));
        for q in [
            "/* @| count",
            "/forms/* @| count",
            "//paragraph @| count",
            "/forms/*//paragraph @| count",
            "//section @| count",
            "//token @| count",
            "/keepers.csv/* @| count",
            // the digest of the whole: the same tree, node for node
            "^ | :subtree-digest",
            "/forms/iliad.docx | :subtree-digest",
        ] {
            assert_eq!(count(&session, q), count(&opener, q), "{format}: {q}");
        }
    }
    let text = handed("text-zip");
    assert_eq!(count(&text, "/forms/* @| count"), "2");
    assert_eq!(count(&text, "/forms/*//paragraph @| count"), "3");
    // a text is no archive: the refusal of a binary source's
    assert!(
        Doc::read(&Source {
            format: "text-zip",
            text: Some("PK"),
            bytes: None,
            options: "",
            url: None,
            files: &[],
        })
        .is_err()
    );
    let _ = std::fs::remove_dir_all(&dir);
}
