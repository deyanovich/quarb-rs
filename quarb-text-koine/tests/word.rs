//! `koine:report.docx`: Word through atrep's importer (declared
//! structure only), the second route beside the native
//! `text:report.docx` — the two agree where litogramma's model and
//! the native reading coincide.

use std::path::Path;

use quarb::QueryResult;

fn values(model: &quarb_text::TextModel, q: &str) -> Vec<String> {
    match quarb::run(q, model).unwrap() {
        QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| model.locator(*n)).collect(),
    }
}

#[test]
fn the_koine_route_agrees_with_the_native_reading() {
    let bytes =
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/iliad.docx"))
            .unwrap();
    let koine = quarb_text_koine::parse_docx(&bytes).unwrap();
    let native = quarb_text_docx::parse(&bytes).unwrap();
    for q in [
        "//section::lemma",
        "//paragraph @| count",
        "*//footnote @| count",
        "//section[::lemma = \"The Quarrel\"]/paragraph[1]::",
    ] {
        assert_eq!(values(&koine, q), values(&native, q), "{q}");
    }
    assert_eq!(
        values(&koine, "//section::lemma"),
        [
            "Book the First",
            "Argument",
            "The Quarrel",
            "Book the Second",
            "Argument"
        ]
    );
}

/// A Word file built here: the body, with the caption styles the two
/// routes take.
fn docx(body: &str) -> Vec<u8> {
    use std::io::Write as _;
    let ns = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
    let document =
        format!("<?xml version=\"1.0\"?><w:document {ns}><w:body>{body}</w:body></w:document>");
    let styles = format!(
        "<?xml version=\"1.0\"?><w:styles {ns}>\
         <w:style w:type=\"paragraph\" w:styleId=\"Caption\"><w:name w:val=\"caption\"/></w:style>\
         </w:styles>"
    );
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut cursor);
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("word/document.xml", o).unwrap();
        z.write_all(document.as_bytes()).unwrap();
        z.start_file("word/styles.xml", o).unwrap();
        z.write_all(styles.as_bytes()).unwrap();
        z.finish().unwrap();
    }
    cursor.into_inner()
}

/// One Word file has one caption a table on both routes (ruled
/// 2026-12-21, lang's L87, "(c)" for both): a caption paragraph is the
/// lemma of the table directly before it where that table has none
/// yet, and of the table directly after it otherwise, and one that no
/// table takes stays a paragraph. atrep's importer hangs a caption
/// that follows a table on that table as its foot, also where the
/// table has a head, and the lowering read the head alone: of two
/// tables each captioned above, the second caption was in no node and
/// the second table had none.
#[test]
fn the_two_routes_give_one_file_one_caption() {
    let p = |text: &str| format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>");
    let caption = |text: &str| {
        format!(
            "<w:p><w:pPr><w:pStyle w:val=\"Caption\"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"
        )
    };
    let table = |cell: &str| {
        format!(
            "<w:tbl><w:tr><w:trPr><w:tblHeader/></w:trPr>\
             <w:tc><w:p><w:r><w:t>Title</w:t></w:r></w:p></w:tc></w:tr>\
             <w:tr><w:tc><w:p><w:r><w:t>{cell}</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"
        )
    };
    for (layout, body, lemmas, paragraphs) in [
        (
            "two tables, each captioned above",
            [
                caption("Table 1: Plays"),
                table("Hamlet"),
                caption("Table 2: Poems"),
                table("Venus and Adonis"),
            ]
            .concat(),
            vec!["Table 1: Plays", "Table 2: Poems"],
            vec![],
        ),
        (
            "two tables, each captioned below",
            [
                table("Hamlet"),
                caption("Table 1: Plays"),
                table("Venus and Adonis"),
                caption("Table 2: Poems"),
            ]
            .concat(),
            vec!["Table 1: Plays", "Table 2: Poems"],
            vec![],
        ),
        (
            "a caption between two tables",
            [table("Hamlet"), caption("Table 1: Plays"), table("Faust")].concat(),
            vec!["Table 1: Plays", "none"],
            vec![],
        ),
        (
            "a caption above and one below, then a paragraph",
            [
                caption("Table 1: Plays"),
                table("Hamlet"),
                caption("A second caption"),
                p("After."),
            ]
            .concat(),
            vec!["Table 1: Plays"],
            vec!["A second caption", "After."],
        ),
    ] {
        let bytes = docx(&body);
        let koine = quarb_text_koine::parse_docx(&bytes).unwrap();
        let native = quarb_text_docx::parse(&bytes).unwrap();
        for (route, m) in [("koine", &koine), ("text", &native)] {
            assert_eq!(
                values(m, r#"//*<tabula> | ::lemma ?? "none""#),
                lemmas,
                "{layout}, {route}"
            );
            assert_eq!(values(m, "//paragraph::"), paragraphs, "{layout}, {route}");
        }
    }
}
