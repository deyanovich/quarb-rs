//! A step that names a table a database has not, or a sheet a
//! workbook has not (the user's ruling of 2026-12-22, "L105: agreed,
//! (a) - warning").
//!
//! A child step directly under a database that names no table of it,
//! or directly under a workbook that names no sheet, answered nothing
//! and said nothing: `/books/* @| count` over a database whose table
//! is `book` was 0, as if the table were empty. The run says so once
//! a name, under UNKNOWN_TABLE for a table and a sheet alike, with
//! the step and the tables or the sheets that are there. The answer
//! is the one it was. It holds under an apex mount and under a name.
//! A wildcard, a pattern, a descendant step and a table that is
//! there name nothing that is missing, and a child that a document
//! lacks is an ordinary answer.
//!
//! Every text held here is what the tool printed when the ruling was
//! built.

use std::io::Write as _;
use std::path::{Path, PathBuf};

/// A workbook of two sheets, `scrolls` and `loans`, a header and one
/// row each.
fn workbook(path: &Path) {
    let f = std::fs::File::create(path).unwrap();
    let mut z = zip::ZipWriter::new(f);
    let o = zip::write::SimpleFileOptions::default();
    let mut put = |name: &str, body: &str| {
        z.start_file(name, o).unwrap();
        z.write_all(body.as_bytes()).unwrap();
    };
    put(
        "[Content_Types].xml",
        r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/worksheets/sheet2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#,
    );
    put(
        "_rels/.rels",
        r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
    );
    put(
        "xl/workbook.xml",
        r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="scrolls" sheetId="1" r:id="rId1"/><sheet name="loans" sheetId="2" r:id="rId2"/></sheets></workbook>"#,
    );
    put(
        "xl/_rels/workbook.xml.rels",
        r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/></Relationships>"#,
    );
    put(
        "xl/worksheets/sheet1.xml",
        r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>title</t></is></c><c r="B1" t="inlineStr"><is><t>author</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>Iliad</t></is></c><c r="B2" t="inlineStr"><is><t>Homer</t></is></c></row></sheetData></worksheet>"#,
    );
    put(
        "xl/worksheets/sheet2.xml",
        r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>title</t></is></c><c r="B1" t="inlineStr"><is><t>reader</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>Iliad</t></is></c><c r="B2" t="inlineStr"><is><t>Solon</t></is></c></row></sheetData></worksheet>"#,
    );
    z.finish().unwrap();
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-unknowntable-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("fk.db")).unwrap();
    db.execute_batch(
        "create table author (id integer primary key, name text);
         create table book (id integer primary key, title text,
                            author_id integer references author(id));
         create table loan (id integer primary key, book_id integer references book(id));
         insert into author values (1, 'Homer');
         insert into author values (2, 'Hesiod');
         insert into book values (1, 'Iliad', 1);
         insert into book values (2, 'Odyssey', 1);
         insert into book values (3, 'Theogony', 2);",
    )
    .unwrap();
    drop(db);
    workbook(&dir.join("works.xlsx"));
    std::fs::write(dir.join("shelf.json"), r#"{"book": [{"title": "Iliad"}]}"#).unwrap();
    std::fs::write(dir.join("erp.model"), "mount erp=fk.db;\n").unwrap();
    std::fs::write(dir.join("wb.model"), "mount wb=works.xlsx;\n").unwrap();
    std::fs::write(dir.join("defs.model"), "def &x: /book/*;\n").unwrap();
    std::fs::write(
        dir.join("role.model"),
        "node /epics/epic: /book/*[::author_id = 1];\n",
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

/// The answer of a run that was told one line, `told`.
fn told(dir: &Path, args: &[&str], line: &str) -> String {
    let (out, err, good) = qua(dir, args);
    assert!(good, "{args:?}: {err}");
    assert_eq!(err, line, "{args:?}");
    out
}

/// The line of a step that names `books` under the database's root.
const NO_BOOKS: &str = "warning UNKNOWN_TABLE (/books): '/books' names no table; the tables \
                        there: author, book, loan. Name what is there: qua man UNKNOWN_TABLE";
/// The same step under the mount's name.
const NO_ERP_BOOKS: &str = "warning UNKNOWN_TABLE (/erp/books): '/erp/books' names no table; the \
                            tables there: author, book, loan. Name what is there: qua man \
                            UNKNOWN_TABLE";
/// A step that names `scroll` under the workbook's root.
const NO_SCROLL: &str = "warning UNKNOWN_TABLE (/scroll): '/scroll' names no sheet; the sheets \
                         there: scrolls, loans. Name what is there: qua man UNKNOWN_TABLE";
const NO_WB_SCROLL: &str = "warning UNKNOWN_TABLE (/wb/scroll): '/wb/scroll' names no sheet; the \
                            sheets there: scrolls, loans. Name what is there: qua man \
                            UNKNOWN_TABLE";

/// Over a database that is the one source: the answer is the empty
/// one it was, and the run names the tables. (Each of these said
/// nothing.)
#[test]
fn a_step_that_names_no_table_is_told() {
    let d = scratch("table");
    for (query, answer) in [
        ("/books/* @| count", "0"),
        ("/books/*::title", ""),
        ("/books", ""),
        ("/books/1::title", ""),
        // the name under a test that would keep nothing of a table
        (r#"/books/*[::title = "Iliad"] @| count"#, "0"),
        (r#"/books[::title = "Iliad"] @| count"#, "0"),
        // one line a name, however many rows ask: a path at the root
        // inside a predicate and inside a body, and one side of a
        // correlation
        ("/book/*[::title = ^/books/*::title] @| count", "0"),
        ("/author/* | .n(^/books/* @| count) | $.n", "0\n0"),
        (r#"/books/* <=> /author/*[::name = "x"] @| count"#, "0"),
    ] {
        assert_eq!(told(&d, &[query, "fk.db"], NO_BOOKS), answer, "{query}");
    }
    // a name that needs quotes is written in them
    assert_eq!(
        told(
            &d,
            &[r#"/"the books"/*"#, "fk.db"],
            "warning UNKNOWN_TABLE (/\"the books\"): '/\"the books\"' names no table; the tables \
             there: author, book, loan. Name what is there: qua man UNKNOWN_TABLE"
        ),
        ""
    );
    // under the mount's options and the tool's, which put layers
    // over the database
    for args in [
        &["/books/* @| count", "fk.db?crosslinks=author"][..],
        &["/books/* @| count", "fk.db?autounits"][..],
        &["--no-graft", "/books/* @| count", "fk.db"][..],
        &["--prov", "/books/* @| count", "fk.db"][..],
        &["--model", "defs.model", "/books/* @| count", "fk.db"][..],
    ] {
        assert_eq!(told(&d, args, NO_BOOKS), "0", "{args:?}");
    }
    // the statement that would count the table is not run, and the
    // scan is told the same
    let (out, err, good) = qua(&d, &["--info", "/books/* @| count", "fk.db"]);
    assert!(good && out == "0", "{out}: {err}");
    assert_eq!(err.lines().last(), Some(NO_BOOKS), "{err}");
    // not shown where warnings are not, and the run fails where a
    // warning is to fail it
    assert_eq!(
        quiet(&d, &["--diagnostics=error", "/books/* @| count", "fk.db"]),
        "0"
    );
    let (out, err, good) = qua(&d, &["--fail-on-warning", "/books/*", "fk.db"]);
    assert_eq!((out.as_str(), err.as_str(), good), ("", NO_BOOKS, false));
    // the code has its page
    let page = quiet(&d, &["man", "UNKNOWN_TABLE"]);
    assert!(
        page.starts_with("UNKNOWN_TABLE — warning, spec\n"),
        "{page}"
    );
}

/// Under a name, on the command line and in a model's mount, the
/// step is told with the mount's name before it. (A first step that
/// names no source is UNKNOWN_SOURCE's, as before.)
#[test]
fn a_step_that_names_no_table_is_told_under_a_mounts_name() {
    let d = scratch("named");
    assert_eq!(
        told(&d, &["/erp/books/* @| count", "erp=fk.db"], NO_ERP_BOOKS),
        "0"
    );
    assert_eq!(
        told(
            &d,
            &["--model", "erp.model", "/erp/books/* @| count"],
            NO_ERP_BOOKS
        ),
        "0"
    );
    assert_eq!(
        told(
            &d,
            &["--model", "erp.model", "/erp/books/*::title"],
            NO_ERP_BOOKS
        ),
        ""
    );
    // a database beside a workbook: each is told of its own
    assert_eq!(
        told(
            &d,
            &["/erp/books/* @| count", "erp=fk.db", "wb=works.xlsx"],
            NO_ERP_BOOKS
        ),
        "0"
    );
    assert_eq!(
        told(
            &d,
            &["/wb/scroll/* @| count", "erp=fk.db", "wb=works.xlsx"],
            NO_WB_SCROLL
        ),
        "0"
    );
    // what is there
    assert_eq!(quiet(&d, &["/erp/book/* @| count", "erp=fk.db"]), "3");
    // the source's name is the first step's matter
    assert_eq!(
        told(
            &d,
            &["/books/* @| count", "erp=fk.db"],
            "warning UNKNOWN_SOURCE (/books): '/books' names no mounted source; the sources: /erp. \
             Name the source: qua man UNKNOWN_SOURCE"
        ),
        "0"
    );
}

/// A workbook's sheets are told as a database's tables are, under
/// the same code.
#[test]
fn a_step_that_names_no_sheet_is_told() {
    let d = scratch("sheet");
    assert_eq!(
        told(&d, &["/scroll/* @| count", "works.xlsx"], NO_SCROLL),
        "0"
    );
    assert_eq!(told(&d, &["/scroll/*::title", "works.xlsx"], NO_SCROLL), "");
    assert_eq!(
        told(
            &d,
            &["/wb/scroll/* @| count", "wb=works.xlsx"],
            NO_WB_SCROLL
        ),
        "0"
    );
    assert_eq!(
        told(&d, &["/wb/scroll/*::title", "wb=works.xlsx"], NO_WB_SCROLL),
        ""
    );
    assert_eq!(
        told(
            &d,
            &["--model", "wb.model", "/wb/scroll/* @| count"],
            NO_WB_SCROLL
        ),
        "0"
    );
    let (out, err, good) = qua(&d, &["--fail-on-warning", "/scroll/*", "works.xlsx"]);
    assert_eq!((out.as_str(), err.as_str(), good), ("", NO_SCROLL, false));
    // what is there, and a row that is not: a sheet's rows are data
    assert_eq!(quiet(&d, &["/scrolls/* @| count", "works.xlsx"]), "1");
    assert_eq!(quiet(&d, &["/scrolls/9", "works.xlsx"]), "");
    assert_eq!(quiet(&d, &["/* | :name", "works.xlsx"]), "scrolls\nloans");
}

/// What names no table says nothing, and neither does what is
/// there: the answers are the ones they were.
#[test]
fn what_names_nothing_and_what_is_there_is_quiet() {
    let d = scratch("quiet");
    for (query, answer) in [
        // the tables that are there, the one with no row among them
        ("/book/* @| count", "3"),
        ("/loan/* @| count", "0"),
        // a row that is not there is an ordinary answer
        ("/loan/7", ""),
        ("/book/9 @| count", "0"),
        // a wildcard, a pattern, a test of the name and a descendant
        // step name no table
        ("/* @| count", "3"),
        ("/book*/* @| count", "3"),
        ("/books*/* @| count", "0"),
        (r#"/*[:name = "books"] @| count"#, "0"),
        ("//books @| count", "0"),
        // a table that is there under a test that keeps nothing
        ("/book[::nosuch = 1]/* @| count", "0"),
        // a path inside a predicate or a body starts at the row: a
        // child a row lacks names no table
        ("/book/*[::title = /books/*::title] @| count", "0"),
        (
            "/book/* | ::title ++ (/books/* @| count)",
            "Iliad0\nOdyssey0\nTheogony0",
        ),
    ] {
        assert_eq!(quiet(&d, &[query, "fk.db"]), answer, "{query}");
    }
    // a model's container stands at the root beside the tables, and
    // a step that names it finds it
    assert_eq!(
        quiet(&d, &["--model", "role.model", "/epics/* @| count", "fk.db"]),
        "2"
    );
    // a source mounted at one of its tables holds rows, and names
    // no table
    assert_eq!(quiet(&d, &["/books/* @| count", "fk.db?root=/book"]), "0");
    // a document declares nothing: a child it lacks is an answer
    assert_eq!(quiet(&d, &["/books/* @| count", "shelf.json"]), "0");
}
