//! A minimal hand-built workbook (inline strings), opened and
//! queried.

use quarb_xlsx::XlsxAdapter;
use std::io::Write as _;

/// The workbook's path, the file written once a process: four tests
/// open it, and each wrote it anew over the others' reads (one of
/// them met half a zip now and then, "Could not find EOCD").
fn fixture() -> std::path::PathBuf {
    static WRITTEN: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    WRITTEN.get_or_init(write_fixture).clone()
}

fn write_fixture() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-xlsx-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.xlsx");
    let f = std::fs::File::create(&path).unwrap();
    let mut z = zip::ZipWriter::new(f);
    let o = zip::write::SimpleFileOptions::default();
    let mut put = |name: &str, body: &str| {
        z.start_file(name, o).unwrap();
        z.write_all(body.as_bytes()).unwrap();
    };
    put(
        "[Content_Types].xml",
        r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#,
    );
    put(
        "_rels/.rels",
        r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
    );
    put(
        "xl/workbook.xml",
        r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="expenses" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
    );
    put(
        "xl/_rels/workbook.xml.rels",
        r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
    );
    put(
        "xl/worksheets/sheet1.xml",
        r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>item</t></is></c><c r="B1" t="inlineStr"><is><t>amount</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>rent</t></is></c><c r="B2"><v>1200</v></c></row><row r="3"><c r="A3" t="inlineStr"><is><t>coffee</t></is></c><c r="B3"><v>87</v></c></row></sheetData></worksheet>"#,
    );
    z.finish().unwrap();
    path
}

#[test]
fn sheets_rows_and_types() {
    let a = XlsxAdapter::open(&fixture()).unwrap();
    let v = |q: &str| match quarb::run(q, &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.locator(n)).collect(),
    };
    assert_eq!(v("/expenses/* @| count"), ["2"]);
    // Numbers arrive numeric; rows are named by sheet row number.
    assert_eq!(v("/expenses/*[::amount > 100]"), ["/expenses/2"]);
    assert_eq!(v("/expenses/2::item"), ["rent"]);
    assert_eq!(v("/expenses/* | ::amount @| sum"), ["1287"]);
}

/// A workbook held in memory reads as the file does: the form a host
/// has that was handed the workbook's bytes.
#[test]
fn a_workbook_from_bytes() {
    let bytes = std::fs::read(fixture()).unwrap();
    let a = XlsxAdapter::from_bytes(&bytes).unwrap();
    let v = |q: &str| match quarb::run(q, &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.locator(n)).collect(),
    };
    assert_eq!(v("/expenses/* @| count"), ["2"]);
    assert_eq!(v("/expenses/2::item"), ["rent"]);
    assert_eq!(v("/expenses/* | ::amount @| sum"), ["1287"]);
    assert!(XlsxAdapter::from_bytes(b"no workbook").is_err());
}

/// The fixture's workbook with two more sheets declared: a worksheet
/// whose part is no XML the reader takes, and a chart sheet.
fn with_a_bad_sheet() -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let o = zip::write::SimpleFileOptions::default();
        let mut put = |name: &str, body: &str| {
            z.start_file(name, o).unwrap();
            z.write_all(body.as_bytes()).unwrap();
        };
        put(
            "[Content_Types].xml",
            r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/worksheets/sheet2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/chartsheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.chartsheet+xml"/></Types>"#,
        );
        put(
            "_rels/.rels",
            r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#,
        );
        put(
            "xl/workbook.xml",
            r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="expenses" sheetId="1" r:id="rId1"/><sheet name="torn" sheetId="2" r:id="rId2"/><sheet name="chart" sheetId="3" r:id="rId3"/></sheets></workbook>"#,
        );
        put(
            "xl/_rels/workbook.xml.rels",
            r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/chartsheet" Target="chartsheets/sheet1.xml"/></Relationships>"#,
        );
        put(
            "xl/worksheets/sheet1.xml",
            r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>item</t></is></c><c r="B1" t="inlineStr"><is><t>amount</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>rent</t></is></c><c r="B2"><v>1200</v></c></row></sheetData></worksheet>"#,
        );
        // a cell whose reference is no cell reference
        put(
            "xl/worksheets/sheet2.xml",
            r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="!!" t="inlineStr"><is><t>item</t></is></c></row></sheetData></worksheet>"#,
        );
        put(
            "xl/chartsheets/sheet1.xml",
            r#"<?xml version="1.0"?><chartsheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"/>"#,
        );
        z.finish().unwrap();
    }
    buf.into_inner()
}

/// A worksheet the reader fails on is left out and the mount says
/// so, once, naming the sheet; a chart sheet holds no table and is
/// left out without a word (ruling 2026-11-13).
/// (The same workbook is quai-wasm/tests/fixtures/torn.xlsx.)
#[test]
fn a_sheet_that_cannot_be_read_is_told_of() {
    let _ = quarb::take_at_mount();
    let a = XlsxAdapter::from_bytes(&with_a_bad_sheet()).unwrap();
    let v = |q: &str| match quarb::run(q, &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.locator(n)).collect(),
    };
    let raised = quarb::take_at_mount();
    assert_eq!(raised.len(), 1, "{raised:?}");
    assert_eq!(raised[0].code, quarb::diagnostic::UNREADABLE_SHEET);
    assert!(
        raised[0]
            .message
            .starts_with("the sheet 'torn' could not be read and is left out: "),
        "{}",
        raised[0].message
    );
    // the sheets that read are there, the other two are not
    assert_eq!(v("/* | :name"), ["expenses"]);
    assert_eq!(v("/expenses/2::item"), ["rent"]);
    // raised at the mount, once: a host takes it where it reports a
    // run (qua/tests/workbook.rs, the session's test)
    assert!(quarb::take_at_mount().is_empty());
}

/// The workbook forwards every method of its relational model (the
/// review of 2026-11-23): the forwarding was written out by hand and
/// lacked the four the model had gained, `surface` among them, so a
/// workbook did not say which properties its sheets lack. A property
/// no row has is told now, as a delimited file tells it.
#[test]
fn a_workbook_says_what_its_sheets_lack() {
    use quarb::ArborAdapter as _;
    let a = XlsxAdapter::open(&fixture()).unwrap();
    let rows = match quarb::run("/expenses/*", &a).unwrap() {
        quarb::QueryResult::Nodes(ns) => ns,
        quarb::QueryResult::Values(_) => panic!("expected nodes"),
    };
    let surface = a.surface(rows[0]).expect("a row says what it has");
    assert_eq!(
        surface.properties,
        Some(vec!["item".to_string(), "amount".to_string()])
    );
    // the kind's words are the workbook's own, still
    assert_eq!(a.traits(rows[0])[0], "row");
    assert!(a.has_trait(rows[0], "row"));
    assert!(!a.has_trait(rows[0], "table"));
}

/// A workbook of the sheets given, each a list of rows by their
/// number in the sheet, each row its cells by their column letter: a
/// text, or (after `#`) a number.
fn workbook(sheets: &[(&str, &[(u32, &[(&str, &str)])])]) -> Vec<u8> {
    let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let o = zip::write::SimpleFileOptions::default();
        let mut put = |name: &str, body: &str| {
            z.start_file(name, o).unwrap();
            z.write_all(body.as_bytes()).unwrap();
        };
        let mut types = String::from(
            r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>"#,
        );
        let (mut listed, mut rels) = (String::new(), String::new());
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
            for (r, cells) in rows.iter() {
                data.push_str(&format!(r#"<row r="{r}">"#));
                for (column, cell) in cells.iter() {
                    match cell.strip_prefix('#') {
                        Some(n) => data.push_str(&format!(r#"<c r="{column}{r}"><v>{n}</v></c>"#)),
                        None => data.push_str(&format!(
                            r#"<c r="{column}{r}" t="inlineStr"><is><t>{cell}</t></is></c>"#
                        )),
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
    buf.into_inner()
}

/// The catalogue of a library under a title: the header on the third
/// row of each sheet, the second row empty, and on the fifth row of
/// the first sheet a cell past the header.
fn titled() -> Vec<u8> {
    workbook(&[
        (
            "scrolls",
            &[
                (1, &[("A", "Catalogue of the library")]),
                (3, &[("A", "Title"), ("B", "Author"), ("C", "Scrolls")]),
                (4, &[("A", "Iliad"), ("B", "Homer"), ("C", "#24")]),
                (
                    5,
                    &[
                        ("A", "Theogony"),
                        ("B", "Hesiod"),
                        ("C", "#1"),
                        ("D", "hymns"),
                    ],
                ),
                (6, &[("A", "Histories"), ("B", "Herodotus"), ("C", "#9")]),
            ],
        ),
        (
            "loans",
            &[
                (1, &[("A", "Loans of the month")]),
                (3, &[("A", "Title"), ("B", "Reader")]),
                (4, &[("A", "Iliad"), ("B", "Solon")]),
            ],
        ),
    ])
}

/// What a query answers over a workbook, a node by its locator, and
/// what the mount was told.
fn read(a: &XlsxAdapter, q: &str) -> Vec<String> {
    match quarb::run(q, a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.locator(n)).collect(),
    }
}

fn told_at_mount() -> Vec<String> {
    quarb::take_at_mount()
        .into_iter()
        .map(|d| format!("{} {}", d.code, d.message))
        .collect()
}

/// The header's row as the mount names it (the user's ruling of
/// 2026-12-22, "L107: agreed: 1(a) (how about ?headerrow=2) and
/// 2(a)"): the sheet's row, counted from one, on every sheet; the
/// rows above it are no rows of the table, and a row below it keeps
/// the number it has in the sheet as its name. A sheet under a title
/// read the title as its header, and its header as a row.
#[test]
fn the_header_stands_on_the_row_the_mount_names() {
    let bytes = titled();
    // without the option: the first row that holds a cell
    let _ = quarb::take_at_mount();
    let a = XlsxAdapter::from_bytes(&bytes).unwrap();
    assert_eq!(
        told_at_mount(),
        [
            "COLUMN_RENAMED sheet 'scrolls': column 2 has no name in the header and reads as 'c2'",
            "COLUMN_RENAMED sheet 'scrolls': column 3 has no name in the header and reads as 'c3'",
            "COLUMN_RENAMED sheet 'scrolls': column 4 has no name in the header and reads as 'c4'",
            "COLUMN_RENAMED sheet 'loans': column 2 has no name in the header and reads as 'c2'"
        ]
    );
    assert_eq!(
        read(&a, "/scrolls/*"),
        [
            "/scrolls/2",
            "/scrolls/3",
            "/scrolls/4",
            "/scrolls/5",
            "/scrolls/6"
        ]
    );
    assert_eq!(
        read(&a, "/scrolls/* | %"),
        [
            "%()",
            "%(\"Catalogue of the library\" = \"Title\"; c2 = \"Author\"; c3 = \"Scrolls\")",
            "%(\"Catalogue of the library\" = \"Iliad\"; c2 = \"Homer\"; c3 = 24)",
            "%(\"Catalogue of the library\" = \"Theogony\"; c2 = \"Hesiod\"; c3 = 1; c4 = \"hymns\")",
            "%(\"Catalogue of the library\" = \"Histories\"; c2 = \"Herodotus\"; c3 = 9)"
        ]
    );
    // the header on the third row, of both sheets; the cell past the
    // header reads by its place, as it did
    let a = XlsxAdapter::from_bytes_at(&bytes, Some(3)).unwrap();
    assert_eq!(
        told_at_mount(),
        ["COLUMN_RENAMED sheet 'scrolls': column 4 has no name in the header and reads as 'c4'"]
    );
    assert_eq!(
        read(&a, "/scrolls/*"),
        ["/scrolls/4", "/scrolls/5", "/scrolls/6"]
    );
    assert_eq!(
        read(&a, "/scrolls/* | %"),
        [
            "%(Title = \"Iliad\"; Author = \"Homer\"; Scrolls = 24)",
            "%(Title = \"Theogony\"; Author = \"Hesiod\"; Scrolls = 1; c4 = \"hymns\")",
            "%(Title = \"Histories\"; Author = \"Herodotus\"; Scrolls = 9)"
        ]
    );
    assert_eq!(read(&a, "/scrolls/4::Title"), ["\"Iliad\""]);
    assert_eq!(read(&a, "/loans/*"), ["/loans/4"]);
    assert_eq!(
        read(&a, "/loans/* | %"),
        ["%(Title = \"Iliad\"; Reader = \"Solon\")"]
    );
    // An empty row named as the header is refused, the option
    // holding for every sheet (lang's reading of the ruling L107,
    // 2026-12-23): a row that holds nothing holds no header. It made
    // a header of no names, `c1`, `c2`.
    assert_eq!(
        XlsxAdapter::from_bytes_at(&bytes, Some(2))
            .err()
            .map(|e| e.to_string())
            .as_deref(),
        Some(
            "headerrow=2: row 2 of the sheet 'scrolls' is empty and holds no header; the option \
             takes the number of the row that holds the header, counted from one; the option holds for every sheet of the workbook, and one sheet is mounted alone under its own row with ?root=SHEET&headerrow=N"
        )
    );
    let _ = quarb::take_at_mount();
    // the last row of a sheet as its header: a table of no rows
    let a = XlsxAdapter::from_bytes_at(&bytes, Some(4)).unwrap();
    let _ = quarb::take_at_mount();
    assert_eq!(read(&a, "/loans/* @| count"), ["0"]);
    assert_eq!(read(&a, "/scrolls/*"), ["/scrolls/5", "/scrolls/6"]);
    // a row past a sheet's last is refused, naming the option and
    // the sheet
    let refusal = |row: usize| match XlsxAdapter::from_bytes_at(&bytes, Some(row)) {
        Ok(_) => panic!("row {row} was read"),
        Err(e) => e.to_string(),
    };
    assert_eq!(
        refusal(5),
        "headerrow=5: the sheet 'loans' has 4 rows; the option takes the number of the row that holds the header, counted from one; the option holds for every sheet of the workbook, and one sheet is mounted alone under its own row with ?root=SHEET&headerrow=N"
    );
    assert_eq!(
        refusal(7),
        "headerrow=7: the sheet 'scrolls' has 6 rows; the option takes the number of the row that holds the header, counted from one; the option holds for every sheet of the workbook, and one sheet is mounted alone under its own row with ?root=SHEET&headerrow=N"
    );
    let _ = quarb::take_at_mount();
}

/// One sheet alone under the option (`?root=scrolls&headerrow=5`;
/// spec: Mounts, "where the mount names one sheet as its root
/// (`?root=`) it is that sheet's alone"): the workbook holds the
/// sheet named and no other, so a row that another sheet lacks
/// refuses nothing. The sheet's own refusal stands, and a name that
/// is no sheet's leaves the workbook with none.
#[test]
fn one_sheet_alone_is_read_under_the_option() {
    let bytes = titled();
    let _ = quarb::take_at_mount();
    // the workbook whole is refused for the sheet that has four rows
    assert!(XlsxAdapter::from_bytes_at(&bytes, Some(5)).is_err());
    let a = XlsxAdapter::from_bytes_sheet_at(&bytes, Some(5), "scrolls").unwrap();
    let _ = quarb::take_at_mount();
    assert_eq!(read(&a, "/*"), ["/scrolls"]);
    assert_eq!(read(&a, "/scrolls/*"), ["/scrolls/6"]);
    // with no row named the sheet alone reads as it does in the
    // workbook whole
    let a = XlsxAdapter::from_bytes_sheet_at(&bytes, None, "loans").unwrap();
    let _ = quarb::take_at_mount();
    assert_eq!(read(&a, "/*"), ["/loans"]);
    // the sheet's own refusal stands
    match XlsxAdapter::from_bytes_sheet_at(&bytes, Some(5), "loans") {
        Ok(_) => panic!("row 5 of a sheet of four rows was read"),
        Err(e) => assert_eq!(
            e.to_string(),
            "headerrow=5: the sheet 'loans' has 4 rows; the option takes the number of the row \
             that holds the header, counted from one"
        ),
    }
    // a name that is no sheet's
    let a = XlsxAdapter::from_bytes_sheet_at(&bytes, Some(5), "nosuch").unwrap();
    assert_eq!(read(&a, "/*"), [] as [&str; 0]);
    let _ = quarb::take_at_mount();
}

/// The rows of a sheet are the sheet's own under the option: where
/// the first rows hold no cell, the header's row is still counted
/// from the sheet's first, a header's row above the first cell is a
/// row of empty cells, and a sheet that holds no cell is the empty
/// table it is without the option.
#[test]
fn the_header_row_is_counted_from_the_sheets_first_row() {
    let bytes = workbook(&[
        (
            "late",
            &[
                (3, &[("A", "Title"), ("B", "Author")]),
                (4, &[("A", "Iliad"), ("B", "Homer")]),
            ],
        ),
        ("blank", &[]),
    ]);
    let _ = quarb::take_at_mount();
    let a = XlsxAdapter::from_bytes_at(&bytes, Some(3)).unwrap();
    assert_eq!(told_at_mount(), Vec::<String>::new());
    assert_eq!(read(&a, "/late/*"), ["/late/4"]);
    assert_eq!(
        read(&a, "/late/* | %"),
        ["%(Title = \"Iliad\"; Author = \"Homer\")"]
    );
    assert_eq!(read(&a, "/blank/* @| count"), ["0"]);
    // a row above the first cell holds nothing, and is refused as an
    // empty row between two others is
    assert_eq!(
        XlsxAdapter::from_bytes_at(&bytes, Some(1))
            .err()
            .map(|e| e.to_string())
            .as_deref(),
        Some(
            "headerrow=1: row 1 of the sheet 'late' is empty and holds no header; the option \
             takes the number of the row that holds the header, counted from one; the option holds for every sheet of the workbook, and one sheet is mounted alone under its own row with ?root=SHEET&headerrow=N"
        )
    );
    let _ = quarb::take_at_mount();
    // without the option, as before: the first row that holds a cell
    // is the header, and the rows are numbered from 2
    let a = XlsxAdapter::from_bytes(&bytes).unwrap();
    assert_eq!(told_at_mount(), Vec::<String>::new());
    assert_eq!(read(&a, "/late/*"), ["/late/2"]);
}

/// A workbook declares its sheets (the user's ruling of 2026-12-22,
/// "L105: agreed, (a) - warning"): a child step from the root under a
/// name none of them carries is told, with the sheets that are
/// there, and answers what it did. A sheet's rows are data, and a
/// row that is not there is an ordinary answer.
#[test]
fn a_workbook_declares_its_sheets() {
    use quarb::ArborAdapter as _;
    let _ = quarb::take_at_mount();
    let a = XlsxAdapter::from_bytes_at(&titled(), Some(3)).unwrap();
    let _ = quarb::take_at_mount();
    let declared = a.declared_children(a.root()).expect("a workbook says");
    assert_eq!(
        (declared.one, declared.many, declared.names),
        (
            "sheet",
            "sheets",
            vec!["scrolls".to_string(), "loans".to_string()]
        )
    );
    let sheet = a.children(a.root())[0];
    assert_eq!(a.declared_children(sheet), None);
    let told = |q: &str| {
        let out = quarb::Query::parse(q, &a)
            .unwrap_or_else(|e| panic!("{q}: {e}"))
            .run(&a, &quarb::Run::default())
            .unwrap_or_else(|e| panic!("{q}: {e}"));
        let answer = match out.result {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect::<Vec<_>>(),
            quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.locator(n)).collect(),
        };
        (
            answer,
            out.diagnostics.iter().map(|d| d.line()).collect::<Vec<_>>(),
        )
    };
    let no_scroll = "warning UNKNOWN_TABLE (/scroll): '/scroll' names no sheet; the sheets there: \
                     scrolls, loans. Name what is there: qua man UNKNOWN_TABLE"
        .to_string();
    assert_eq!(
        told("/scroll/* @| count"),
        (vec!["0".to_string()], vec![no_scroll.clone()])
    );
    assert_eq!(told("/scroll/*::Title"), (vec![], vec![no_scroll]));
    // what is there is quiet, a row that is not there too
    assert_eq!(told("/scrolls/* @| count"), (vec!["3".to_string()], vec![]));
    assert_eq!(told("/scrolls/99"), (vec![], vec![]));
    assert_eq!(told("/* @| count"), (vec!["2".to_string()], vec![]));
    assert_eq!(told("//scroll @| count"), (vec!["0".to_string()], vec![]));
}
