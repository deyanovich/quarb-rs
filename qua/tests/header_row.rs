//! The header's row of a tabular source, and a record longer than
//! its header (the user's ruling of 2026-12-22, "L107: agreed: 1(a)
//! (how about ?headerrow=2) and 2(a)").
//!
//! `?headerrow=N` names the row that holds the header of a delimited
//! file or of every sheet of a workbook: the row as the source counts
//! it, from one, a file's line or a sheet's row, empty ones counted.
//! The rows above it are no rows of the table, and a sheet's row
//! below it keeps the number it has in the sheet as its name. A
//! source under a title read the title as its header, and the option
//! was refused, "unknown option 'headerrow='".
//!
//! The cells of a record of a delimited file past the header's width
//! are kept under positional names, `c3`, with COLUMN_RENAMED, as a
//! workbook reads a cell past its header. They were dropped with no
//! word: `3,4,5` under `a,b` read `%(a = "3"; b = "4")`.
//!
//! Every text held here is what the tool printed when the ruling was
//! built.

use std::io::Write as _;
use std::path::{Path, PathBuf};

/// A sheet's cell: a text, or a number as written.
enum Cell {
    Text(&'static str),
    Number(&'static str),
}
use Cell::{Number, Text};

/// A workbook of the sheets given, each a list of rows by their
/// number in the sheet, each row its cells by their column letter.
fn workbook(path: &Path, sheets: &[(&str, Vec<(u32, Vec<(&str, Cell)>)>)]) {
    let f = std::fs::File::create(path).unwrap();
    let mut z = zip::ZipWriter::new(f);
    let o = zip::write::SimpleFileOptions::default();
    let mut put = |name: &str, body: &str| {
        z.start_file(name, o).unwrap();
        z.write_all(body.as_bytes()).unwrap();
    };
    let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let mut types = String::from(
        r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>"#,
    );
    let mut listed = String::new();
    let mut rels = String::new();
    for (i, (name, _)) in sheets.iter().enumerate() {
        let n = i + 1;
        types.push_str(&format!(
            r#"<Override PartName="/xl/worksheets/sheet{n}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#
        ));
        listed.push_str(&format!(
            r#"<sheet name="{name}" sheetId="{n}" r:id="rId{n}"/>"#
        ));
        rels.push_str(&format!(
            r#"<Relationship Id="rId{n}" Type="{rel}/worksheet" Target="worksheets/sheet{n}.xml"/>"#
        ));
    }
    types.push_str("</Types>");
    put("[Content_Types].xml", &types);
    put(
        "_rels/.rels",
        &format!(
            r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
        ),
    );
    put(
        "xl/workbook.xml",
        &format!(
            r#"<?xml version="1.0"?><workbook xmlns="{main}" xmlns:r="{rel}"><sheets>{listed}</sheets></workbook>"#
        ),
    );
    put(
        "xl/_rels/workbook.xml.rels",
        &format!(
            r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#
        ),
    );
    for (i, (_, rows)) in sheets.iter().enumerate() {
        let mut data = String::new();
        for (r, cells) in rows {
            data.push_str(&format!(r#"<row r="{r}">"#));
            for (column, cell) in cells {
                match cell {
                    Text(t) => data.push_str(&format!(
                        r#"<c r="{column}{r}" t="inlineStr"><is><t>{t}</t></is></c>"#
                    )),
                    Number(n) => data.push_str(&format!(r#"<c r="{column}{r}"><v>{n}</v></c>"#)),
                }
            }
            data.push_str("</row>");
        }
        put(
            &format!("xl/worksheets/sheet{}.xml", i + 1),
            &format!(
                r#"<?xml version="1.0"?><worksheet xmlns="{main}"><sheetData>{data}</sheetData></worksheet>"#
            ),
        );
    }
    z.finish().unwrap();
}

/// The catalogue of a library under a title: the header on the third
/// line, an empty line above it.
const TITLED: &str = "Catalogue of the library\n\nTitle,Author,Scrolls\nIliad,Homer,24\n\
                      Theogony,Hesiod,1\nHistories,Herodotus,9\n";

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-headerrow-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("titled.csv"), TITLED).unwrap();
    std::fs::write(dir.join("titled.tsv"), TITLED.replace(',', "\t")).unwrap();
    std::fs::write(dir.join("ragged.csv"), "a,b\n1,2\n3,4,5\n6\n").unwrap();
    std::fs::write(dir.join("shelf.json"), r#"{"books": [{"title": "Iliad"}]}"#).unwrap();
    // the same catalogue as a workbook, its header on the third row
    // of each sheet; the fifth row of the first holds a cell past
    // the header
    workbook(
        &dir.join("titled.xlsx"),
        &[
            (
                "scrolls",
                vec![
                    (1, vec![("A", Text("Catalogue of the library"))]),
                    (
                        3,
                        vec![
                            ("A", Text("Title")),
                            ("B", Text("Author")),
                            ("C", Text("Scrolls")),
                        ],
                    ),
                    (
                        4,
                        vec![
                            ("A", Text("Iliad")),
                            ("B", Text("Homer")),
                            ("C", Number("24")),
                        ],
                    ),
                    (
                        5,
                        vec![
                            ("A", Text("Theogony")),
                            ("B", Text("Hesiod")),
                            ("C", Number("1")),
                            ("D", Text("hymns")),
                        ],
                    ),
                    (
                        6,
                        vec![
                            ("A", Text("Histories")),
                            ("B", Text("Herodotus")),
                            ("C", Number("9")),
                        ],
                    ),
                ],
            ),
            (
                "loans",
                vec![
                    (1, vec![("A", Text("Loans of the month"))]),
                    (3, vec![("A", Text("Title")), ("B", Text("Reader"))]),
                    (4, vec![("A", Text("Iliad")), ("B", Text("Solon"))]),
                ],
            ),
        ],
    );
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

/// What a run that is refused was told.
fn refused(dir: &Path, args: &[&str]) -> String {
    let (out, err, good) = qua(dir, args);
    assert!(!good && out.is_empty(), "{args:?}: {out}");
    err
}

/// The line of a column that is named by its place.
fn renamed(within: &str, place: usize) -> String {
    format!(
        "warning COLUMN_RENAMED (mount): {within}column {place} has no name in the header and \
         reads as 'c{place}'"
    )
}

/// A record longer than its header keeps its cells, read as a stream
/// and read whole: the third cell of `3,4,5` under `a,b` is `c3`, and
/// the mount says that the column was named by its place. The
/// records that are no longer than the header read as they did.
#[test]
fn a_record_longer_than_its_header_keeps_its_cells() {
    let d = scratch("long");
    let told = renamed("", 3);
    for reader in [&[][..], &["--no-stream"][..]] {
        let run = |q: &str| {
            let mut args = reader.to_vec();
            args.extend([q, "ragged.csv"]);
            let (out, err, good) = qua(&d, &args);
            assert!(good, "{args:?}: {err}");
            assert_eq!(err, told, "{args:?}");
            out
        };
        // (it was `%(a = "3"; b = "4")`, and nothing was told)
        assert_eq!(
            run("/row | %"),
            "%(a = \"1\"; b = \"2\")\n%(a = \"3\"; b = \"4\"; c3 = \"5\")\n%(a = \"6\")"
        );
        // (it was null three times, under UNKNOWN_PROPERTY)
        assert_eq!(run("/row::c3"), "null\n5\nnull");
        assert_eq!(run("^ | :::columns"), "@(\"a\"; \"b\"; \"c3\")");
        // (the table had the columns a and b)
        assert_eq!(
            run("/row @| #"),
            "#(@(a; b; c3);\n  %(1; 2; null);\n  %(3; 4; 5);\n  %(6; null; null))"
        );
        // what each record wrote is counted as before
        assert_eq!(run("/row | :::n-fields"), "2\n3\n1");
    }
    // under a name, and where warnings are not shown
    let (out, err, good) = qua(&d, &["/r/row[2] | %", "r=ragged.csv"]);
    assert_eq!(
        (out.as_str(), err.as_str(), good),
        ("%(a = \"3\"; b = \"4\"; c3 = \"5\")", told.as_str(), true)
    );
    assert_eq!(
        quiet(&d, &["--diagnostics=error", "/row[2] | %", "ragged.csv"]),
        "%(a = \"3\"; b = \"4\"; c3 = \"5\")"
    );
    // the columns that are there are the surface: a name past them
    // is told with them
    let (_, err, _) = qua(&d, &["/row::c4", "ragged.csv"]);
    assert_eq!(
        err,
        format!(
            "{told}\nwarning UNKNOWN_PROPERTY (/row): no property 'c4' on /row; its properties: \
             a, b, c3. Spell it another way: qua man UNKNOWN_PROPERTY"
        )
    );
}

/// The header of a delimited file on the line the mount names. With
/// no option the first line is the header, the title here, and the
/// records under it are longer than it.
#[test]
fn the_header_of_a_delimited_file_stands_on_the_line_named() {
    let d = scratch("line");
    std::fs::write(d.join("lib.model"), "mount lib=titled.csv?headerrow=3;\n").unwrap();
    let rows = "%(Title = \"Iliad\"; Author = \"Homer\"; Scrolls = \"24\")\n\
                %(Title = \"Theogony\"; Author = \"Hesiod\"; Scrolls = \"1\")\n\
                %(Title = \"Histories\"; Author = \"Herodotus\"; Scrolls = \"9\")";
    let under_the_title = "%(\"Catalogue of the library\" = \"Title\"; c2 = \"Author\"; c3 = \"Scrolls\")\n\
                           %(\"Catalogue of the library\" = \"Iliad\"; c2 = \"Homer\"; c3 = \"24\")\n\
                           %(\"Catalogue of the library\" = \"Theogony\"; c2 = \"Hesiod\"; c3 = \"1\")\n\
                           %(\"Catalogue of the library\" = \"Histories\"; c2 = \"Herodotus\"; c3 = \"9\")";
    let two_renamed = format!("{}\n{}", renamed("", 2), renamed("", 3));
    for reader in [&[][..], &["--no-stream"][..]] {
        let run = |q: &str, source: &str| {
            let mut args = reader.to_vec();
            args.extend([q, source]);
            qua(&d, &args)
        };
        // (the option was refused: "unknown option 'headerrow='")
        assert_eq!(
            run("/row | %", "titled.csv?headerrow=3"),
            (rows.to_string(), String::new(), true)
        );
        // (each record was its first cell alone, and nothing was told)
        assert_eq!(
            run("/row | %", "titled.csv"),
            (under_the_title.to_string(), two_renamed.clone(), true)
        );
        // the first line named is the first line
        assert_eq!(
            run("/row | %", "titled.csv?headerrow=1"),
            run("/row | %", "titled.csv")
        );
    }
    // the rows of the table are the lines under the header: three,
    // the first of them the first row
    assert_eq!(
        quiet(&d, &["/row", "titled.csv?headerrow=3"]),
        "/row[1]\n/row[2]\n/row[3]"
    );
    assert_eq!(quiet(&d, &["^ | :::n-rows", "titled.csv?headerrow=3"]), "3");
    assert_eq!(
        quiet(&d, &["^ | :::columns", "titled.csv?headerrow=3"]),
        "@(\"Title\"; \"Author\"; \"Scrolls\")"
    );
    assert_eq!(
        quiet(&d, &["/row | ::Scrolls @| sum", "titled.csv?headerrow=3"]),
        "34"
    );
    assert_eq!(
        quiet(&d, &["/row @| #", "titled.csv?headerrow=3"]),
        "#(@(Title; Author; Scrolls);\n  %(\"Iliad\"; \"Homer\"; 24);\n  \
         %(\"Theogony\"; \"Hesiod\"; 1);\n  %(\"Histories\"; \"Herodotus\"; 9))"
    );
    // the kin of CSV, a mount under a name, a model's mount, and the
    // option beside another
    let titles = "Iliad\nTheogony\nHistories";
    for args in [
        &["/row | ::Title", "titled.tsv?headerrow=3"][..],
        &["/lib/row | ::Title", "lib=titled.csv?headerrow=3"][..],
        &["--model", "lib.model", "/lib/row | ::Title"][..],
        &["/row | ::Title", "titled.csv?headerrow=3&delimiter=comma"][..],
        &["/row | ::Title", "titled.csv?delimiter=comma&headerrow=3"][..],
    ] {
        assert_eq!(quiet(&d, args), titles, "{args:?}");
    }
    // a directory whose files are grafted hands the option to its
    // delimited files, as it hands them `delimiter=`
    std::fs::create_dir_all(d.join("shelf")).unwrap();
    std::fs::write(d.join("shelf/titled.csv"), TITLED).unwrap();
    assert_eq!(
        quiet(
            &d,
            &["/titled.csv/row | ::Title", "shelf?graft&headerrow=3"]
        ),
        titles
    );
    // An empty line named as the header is refused, read as a stream
    // and read whole: a line that holds nothing holds no header
    // (lang's reading of the ruling, 2026-12-23). It read as
    // `?headerrow=3` with no word.
    for reader in [&[][..], &["--no-stream"][..]] {
        let mut args = reader.to_vec();
        args.extend(["/row | %", "titled.csv?headerrow=2"]);
        assert_eq!(
            refused(&d, &args),
            "error SOURCE_NOT_OPENED (mount): mount 'titled.csv?headerrow=2': parsing CSV: \
             headerrow=2: line 2 of the file is empty and holds no header; the option takes the \
             number of the line that holds the header, counted from one. Check the source: qua \
             man SOURCE_NOT_OPENED"
        );
    }
    // the last line as the header: its cells are the columns, and
    // the table has no row
    assert_eq!(quiet(&d, &["/row | %", "titled.csv?headerrow=6"]), "");
    assert_eq!(
        quiet(&d, &["^ | :::columns", "titled.csv?headerrow=6"]),
        "@(\"Histories\"; \"Herodotus\"; \"9\")"
    );
    // A file's first line that declares the delimiter, `sep=;`, is a
    // line of the file: the header under a title is on the third.
    std::fs::write(
        d.join("sep.csv"),
        "sep=;\nCatalogue\nTitle;Author\nIliad;Homer\n",
    )
    .unwrap();
    for reader in [&[][..], &["--no-stream"][..]] {
        let mut args = reader.to_vec();
        args.extend(["/row | %", "sep.csv?headerrow=3"]);
        assert_eq!(quiet(&d, &args), "%(Title = \"Iliad\"; Author = \"Homer\")");
    }
    assert_eq!(
        qua(&d, &["/row | %", "sep.csv?headerrow=2"]),
        qua(&d, &["/row | %", "sep.csv"])
    );
}

/// The header of a workbook on the row the mount names, on every
/// sheet, and the rows below it by their numbers in the sheet.
#[test]
fn the_header_of_a_workbook_stands_on_the_row_named() {
    let d = scratch("row");
    std::fs::write(d.join("wb.model"), "mount wb=titled.xlsx?headerrow=3;\n").unwrap();
    // the cell past the header, on the fifth row, as before
    let told = renamed("sheet 'scrolls': ", 4);
    let run = |q: &str, source: &str| {
        let (out, err, good) = qua(&d, &[q, source]);
        assert!(good, "{q}: {err}");
        assert_eq!(err, told, "{q}");
        out
    };
    // (the option was refused; without it the title is the header,
    // the second row an empty record and the header a row)
    assert_eq!(
        run("/scrolls/* | %", "titled.xlsx?headerrow=3"),
        "%(Title = \"Iliad\"; Author = \"Homer\"; Scrolls = 24)\n\
         %(Title = \"Theogony\"; Author = \"Hesiod\"; Scrolls = 1; c4 = \"hymns\")\n\
         %(Title = \"Histories\"; Author = \"Herodotus\"; Scrolls = 9)"
    );
    // a row keeps the number it has in the sheet
    assert_eq!(
        run("/scrolls/*", "titled.xlsx?headerrow=3"),
        "/scrolls/4\n/scrolls/5\n/scrolls/6"
    );
    assert_eq!(run("/scrolls/4::Title", "titled.xlsx?headerrow=3"), "Iliad");
    assert_eq!(
        run("/scrolls/* | ::Scrolls @| sum", "titled.xlsx?headerrow=3"),
        "34"
    );
    // the second sheet under the same option
    assert_eq!(
        run("/loans/* | %", "titled.xlsx?headerrow=3"),
        "%(Title = \"Iliad\"; Reader = \"Solon\")"
    );
    assert_eq!(run("/loans/*", "titled.xlsx?headerrow=3"), "/loans/4");
    // under a name, and in a model's mount
    assert_eq!(
        run("/wb/scrolls/*", "wb=titled.xlsx?headerrow=3"),
        "/wb/scrolls/4\n/wb/scrolls/5\n/wb/scrolls/6"
    );
    let (out, err, good) = qua(&d, &["--model", "wb.model", "/wb/scrolls/* | ::Title"]);
    assert_eq!(
        (out.as_str(), err.as_str(), good),
        ("Iliad\nTheogony\nHistories", told.as_str(), true)
    );
    // without the option, as it was
    let (out, err, good) = qua(&d, &["/scrolls/*", "titled.xlsx"]);
    assert!(good, "{err}");
    assert_eq!(
        out,
        "/scrolls/2\n/scrolls/3\n/scrolls/4\n/scrolls/5\n/scrolls/6"
    );
    assert_eq!(
        err,
        [
            renamed("sheet 'scrolls': ", 2),
            renamed("sheet 'scrolls': ", 3),
            renamed("sheet 'scrolls': ", 4),
            renamed("sheet 'loans': ", 2)
        ]
        .join("\n")
    );
    let (out, _, _) = qua(&d, &["/loans/* | %", "titled.xlsx"]);
    assert_eq!(
        out,
        "%()\n%(\"Loans of the month\" = \"Title\"; c2 = \"Reader\")\n\
         %(\"Loans of the month\" = \"Iliad\"; c2 = \"Solon\")"
    );
    // An empty row named as the header is refused: a row that holds
    // nothing holds no header (lang's reading of the ruling,
    // 2026-12-23), and the option holds for every sheet, so the
    // sheet that is asked for is not read either. (It made a header
    // of no names, `c1`, `c2`.)
    for query in ["/loans/* | %", "/scrolls/* | %"] {
        assert_eq!(
            refused(&d, &[query, "titled.xlsx?headerrow=2"]),
            "error SOURCE_NOT_OPENED (mount): mount 'titled.xlsx?headerrow=2': opening workbook titled.xlsx: headerrow=2: row 2 of the sheet 'scrolls' is empty and holds no header; the option takes the number of the row that holds the header, counted from one; the option holds for every sheet of the workbook, and one sheet is mounted alone under its own row with ?root=SHEET&headerrow=N. Check the source: qua man SOURCE_NOT_OPENED"
        );
    }
    // the last row of a sheet as its header: a table of no rows
    assert_eq!(run("/loans/* @| count", "titled.xlsx?headerrow=4"), "0");
    assert_eq!(
        run("/scrolls/*", "titled.xlsx?headerrow=4"),
        "/scrolls/5\n/scrolls/6"
    );
}

/// The rows are the sheet's own under the option, also where the
/// sheet's first rows hold no cell: the header on the third row is
/// `?headerrow=3`, and the row under it is the fourth. Without the
/// option the first row that holds a cell is the header and the rows
/// are numbered from 2, as before.
#[test]
fn a_sheets_rows_are_counted_from_its_first_row() {
    let d = scratch("late");
    workbook(
        &d.join("late.xlsx"),
        &[
            (
                "late",
                vec![
                    (3, vec![("A", Text("Title")), ("B", Text("Author"))]),
                    (4, vec![("A", Text("Iliad")), ("B", Text("Homer"))]),
                ],
            ),
            ("blank", vec![]),
        ],
    );
    assert_eq!(quiet(&d, &["/late/*", "late.xlsx?headerrow=3"]), "/late/4");
    assert_eq!(
        quiet(&d, &["/late/* | %", "late.xlsx?headerrow=3"]),
        "%(Title = \"Iliad\"; Author = \"Homer\")"
    );
    // a sheet that holds no cell is the empty table it is without
    // the option
    assert_eq!(
        quiet(&d, &["/blank/* @| count", "late.xlsx?headerrow=3"]),
        "0"
    );
    // a row above the first cell named as the header holds nothing,
    // and is refused as an empty row between two others is (it read
    // as a row of empty cells, `c1`, `c2`)
    assert_eq!(
        refused(&d, &["/late/* | %", "late.xlsx?headerrow=1"]),
        "error SOURCE_NOT_OPENED (mount): mount 'late.xlsx?headerrow=1': opening workbook late.xlsx: headerrow=1: row 1 of the sheet 'late' is empty and holds no header; the option takes the number of the row that holds the header, counted from one; the option holds for every sheet of the workbook, and one sheet is mounted alone under its own row with ?root=SHEET&headerrow=N. Check the source: qua man SOURCE_NOT_OPENED"
    );
    // without the option
    assert_eq!(quiet(&d, &["/late/*", "late.xlsx"]), "/late/2");
    assert_eq!(
        quiet(&d, &["/late/* | %", "late.xlsx"]),
        "%(Title = \"Iliad\"; Author = \"Homer\")"
    );
}

/// A header's row that is no row is refused, in words that name the
/// option and say what it takes: a value that is no whole number
/// from one, and a row past the last, of a file or of a sheet.
#[test]
fn a_header_row_that_is_not_there_is_refused() {
    let d = scratch("refused");
    const TAKES: &str = "headerrow= takes the number of the row that holds the header, counted \
                         from one, as in ?headerrow=3";
    for value in ["=0", "=three", "=", "", "=-1", "=+3", "=2.0"] {
        for file in ["titled.csv", "titled.xlsx"] {
            let source = format!("{file}?headerrow{value}");
            assert_eq!(
                refused(&d, &["/* @| count", &source]),
                format!("error SYNTAX (mount): parse error: {file}: {TAKES}"),
                "{source}"
            );
        }
    }
    // under a name the same
    assert_eq!(
        refused(&d, &["/lib/row | %", "lib=titled.csv?headerrow=0"]),
        format!("error SYNTAX (mount): parse error: titled.csv: {TAKES}")
    );
    // a line past the file's last, read as a stream and read whole
    // (what the opening shows: the file is asked how many lines it
    // has)
    for reader in [&[][..], &["--no-stream"][..]] {
        let mut args = reader.to_vec();
        args.extend(["/row | %", "titled.csv?headerrow=7"]);
        assert_eq!(
            refused(&d, &args),
            "error SOURCE_NOT_OPENED (mount): mount 'titled.csv?headerrow=7': parsing CSV: \
             headerrow=7: the file has 6 lines; the option takes the number of the line that \
             holds the header, counted from one. Check the source: qua man SOURCE_NOT_OPENED"
        );
    }
    // a row past a sheet's last: the first sheet has six rows and
    // the second four, and the option holds for every sheet
    assert_eq!(
        refused(&d, &["/scrolls/* | %", "titled.xlsx?headerrow=7"]),
        "error SOURCE_NOT_OPENED (mount): mount 'titled.xlsx?headerrow=7': opening workbook titled.xlsx: headerrow=7: the sheet 'scrolls' has 6 rows; the option takes the number of the row that holds the header, counted from one; the option holds for every sheet of the workbook, and one sheet is mounted alone under its own row with ?root=SHEET&headerrow=N. Check the source: qua man SOURCE_NOT_OPENED"
    );
    assert_eq!(
        refused(&d, &["/scrolls/* | %", "titled.xlsx?headerrow=5"]),
        "error SOURCE_NOT_OPENED (mount): mount 'titled.xlsx?headerrow=5': opening workbook titled.xlsx: headerrow=5: the sheet 'loans' has 4 rows; the option takes the number of the row that holds the header, counted from one; the option holds for every sheet of the workbook, and one sheet is mounted alone under its own row with ?root=SHEET&headerrow=N. Check the source: qua man SOURCE_NOT_OPENED"
    );
    // the first line of a file that declares its delimiter is no
    // header
    std::fs::write(
        d.join("sep.csv"),
        "sep=;\nCatalogue\nTitle;Author\nIliad;Homer\n",
    )
    .unwrap();
    for reader in [&[][..], &["--no-stream"][..]] {
        let mut args = reader.to_vec();
        args.extend(["/row | %", "sep.csv?headerrow=1"]);
        assert_eq!(
            refused(&d, &args),
            "error SOURCE_NOT_OPENED (mount): mount 'sep.csv?headerrow=1': parsing CSV: \
             headerrow=1: line 1 of the file is its sep= declaration, which is no header; the \
             option takes the number of the line that holds the header, counted from one. Check \
             the source: qua man SOURCE_NOT_OPENED"
        );
    }
}

/// On a source that has no header's row the option is refused, as an
/// option the opener does not know is: a JSON file, and a database,
/// under a name and by the tool's own door for its file (where the
/// option was passed over and the query answered).
#[test]
fn the_option_is_refused_on_a_source_that_has_no_header() {
    let d = scratch("none");
    let db = rusqlite::Connection::open(d.join("fk.db")).unwrap();
    db.execute_batch(
        "create table book (id integer primary key, title text);
         insert into book values (1, 'Iliad');",
    )
    .unwrap();
    drop(db);
    const NONE: &str = "headerrow= names the row that holds the header of a tabular source (a \
                        delimited file's line, a row of every sheet of a workbook); this source \
                        has none";
    assert_eq!(
        refused(&d, &["/books/*::title", "shelf.json?headerrow=2"]),
        format!("error SYNTAX (mount): parse error: shelf.json: {NONE}")
    );
    assert_eq!(
        refused(&d, &["/s/books/*::title", "s=shelf.json?headerrow=2"]),
        format!("error SYNTAX (mount): parse error: shelf.json: {NONE}")
    );
    assert_eq!(
        refused(&d, &["/erp/book/*::title", "erp=fk.db?headerrow=2"]),
        format!("error SYNTAX (mount): parse error: fk.db: {NONE}")
    );
    assert_eq!(
        refused(&d, &["/book/*::title", "fk.db?headerrow=2"]),
        format!("error SYNTAX (mount): parse error: fk.db: {NONE}")
    );
    // the list of what a file takes names the option
    assert_eq!(
        refused(&d, &["/books/*::title", "shelf.json?nosuch=2"]),
        "error SYNTAX (mount): parse error: unknown option 'nosuch=' on shelf.json — a file or \
         directory takes encoding=, \
         format=, graft=, crosslinks=, schema=, delimiter=, decimal=, null=, headerrow=, and a \
         directory graft and include="
    );
}

/// Where the mount names one sheet as its root, the header's row is
/// that sheet's alone, and no other sheet is looked at (spec: Mounts,
/// "where the mount names one sheet as its root (`?root=`) it is that
/// sheet's alone"; the documents' session's ruling of 2026-12-23).
/// The option was asked of every sheet, so
/// `titled.xlsx?root=scrolls&headerrow=5` was refused for the sheet
/// `loans`, which has four rows. Without a root the option holds for
/// every sheet, as before.
#[test]
fn under_a_root_the_header_row_is_that_sheets_alone() {
    let d = scratch("root");
    // the workbook whole is refused for the sheet that lacks the row
    assert_eq!(
        refused(&d, &["/scrolls/* | %", "titled.xlsx?headerrow=5"]),
        "error SOURCE_NOT_OPENED (mount): mount 'titled.xlsx?headerrow=5': opening workbook titled.xlsx: headerrow=5: the sheet 'loans' has 4 rows; the option takes the number of the row that holds the header, counted from one; the option holds for every sheet of the workbook, and one sheet is mounted alone under its own row with ?root=SHEET&headerrow=N. Check the source: qua man SOURCE_NOT_OPENED"
    );
    // the one sheet under its fifth row, the two options in either
    // order, and the root by the tool's switch
    let row = r#"%(Theogony = "Histories"; Hesiod = "Herodotus"; "1" = 9)"#;
    for args in [
        &["/* | %", "titled.xlsx?root=scrolls&headerrow=5"][..],
        &["/* | %", "titled.xlsx?headerrow=5&root=scrolls"][..],
        &["/* | %", "titled.xlsx?root=/scrolls&headerrow=5"][..],
        &["--root", "scrolls", "/* | %", "titled.xlsx?headerrow=5"][..],
    ] {
        let (out, _, good) = qua(&d, args);
        assert!(good, "{args:?}");
        assert_eq!(out, row, "{args:?}");
    }
    // a row keeps its number in the sheet as its name
    let (out, _, good) = qua(&d, &["/*", "titled.xlsx?root=scrolls&headerrow=5"]);
    assert!(good);
    assert_eq!(out, "/6");
    // the other sheet under a row of its own
    let (out, _, good) = qua(&d, &["/* | %", "titled.xlsx?root=loans&headerrow=3"]);
    assert!(good);
    assert_eq!(out, r#"%(Title = "Iliad"; Reader = "Solon")"#);
    assert_eq!(
        quiet(&d, &["/* @| count", "titled.xlsx?root=loans&headerrow=4"]),
        "0"
    );
    // under a name
    let (out, _, good) = qua(&d, &["/s/* | %", "s=titled.xlsx?root=scrolls&headerrow=5"]);
    assert!(good);
    assert_eq!(out, row);
    // the sheet's own refusal stands: a row past its end
    assert_eq!(
        refused(&d, &["/* | %", "titled.xlsx?root=loans&headerrow=5"]),
        "error SOURCE_NOT_OPENED (mount): mount 'titled.xlsx?root=loans&headerrow=5': opening \
         workbook titled.xlsx: headerrow=5: the sheet 'loans' has 4 rows; the option takes the \
         number of the row that holds the header, counted from one. Check the source: qua man \
         SOURCE_NOT_OPENED"
    );
    // a root that names no sheet is refused as a root that names
    // nothing is: the same words with the option and without it
    // (without it the workbook opens whole, and its sheets under
    // their titles tell of the columns they name by place first)
    let nothing = |options: &str| {
        format!(
            "error SOURCE_NOT_OPENED (mount): mount 'titled.xlsx?{options}': root: no node at \
             \"nosuch\" ('nosuch' names nothing under /). Check the source: qua man \
             SOURCE_NOT_OPENED"
        )
    };
    assert_eq!(
        refused(&d, &["/* | %", "titled.xlsx?root=nosuch&headerrow=5"]),
        nothing("root=nosuch&headerrow=5")
    );
    let said = refused(&d, &["/* | %", "titled.xlsx?root=nosuch"]);
    assert_eq!(said.lines().last(), Some(nothing("root=nosuch").as_str()));
    // A mount that names one sheet as its root holds that sheet
    // alone, whether or not it names a row: nothing is told of a
    // sheet that is not mounted. (`titled.xlsx?root=loans` warned of
    // the columns of `scrolls`; lang's use case of 2026-12-23.)
    let (out, err, good) = qua(&d, &["/* | %", "titled.xlsx?root=loans"]);
    assert!(good, "{err}");
    let under_the_title = "%()\n%(\"Loans of the month\" = \"Title\"; c2 = \"Reader\")\n\
                           %(\"Loans of the month\" = \"Iliad\"; c2 = \"Solon\")";
    assert_eq!(out, under_the_title);
    let of_loans = renamed("sheet 'loans': ", 2);
    assert_eq!(err, of_loans);
}
