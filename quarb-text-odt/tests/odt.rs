//! The Tom Sawyer fixture (pandoc's .odt and its flat .fodt from
//! one Markdown source): headings by outline level, the quote
//! style, bullet and nested numbered lists, the declared header
//! row, inline footnotes with their callouts, bookmarks, links,
//! emphasis and code spans, and `meta.xml` — asserted at the
//! block level and through real queries. Hand-built packages
//! cover what pandoc does not write: the parent-chain outline
//! level, tracked changes, index marks, reference fields and an
//! endnote.

use std::io::Write;

use quarb::{ArborAdapter, QueryResult};
use quarb_text::Block;
use quarb_text_odt::{blocks, declares_text, parse};

const ODT: &[u8] = include_bytes!("fixtures/tom-sawyer.odt");
const FODT: &[u8] = include_bytes!("fixtures/tom-sawyer.fodt");

fn values(model: &quarb_text::TextModel, q: &str) -> Vec<String> {
    match quarb::run(q, model).unwrap() {
        QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        QueryResult::Nodes(ns) => ns
            .iter()
            .map(|n| model.name(*n).unwrap_or_default())
            .collect(),
    }
}

fn package(content: &str, styles: &str, meta: Option<&str>) -> Vec<u8> {
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut cursor);
        let opts = zip::write::SimpleFileOptions::default();
        z.start_file("mimetype", opts).unwrap();
        z.write_all(b"application/vnd.oasis.opendocument.text")
            .unwrap();
        z.start_file("content.xml", opts).unwrap();
        z.write_all(content.as_bytes()).unwrap();
        z.start_file("styles.xml", opts).unwrap();
        z.write_all(styles.as_bytes()).unwrap();
        if let Some(m) = meta {
            z.start_file("meta.xml", opts).unwrap();
            z.write_all(m.as_bytes()).unwrap();
        }
        z.finish().unwrap();
    }
    cursor.into_inner()
}

const NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0""#;

fn content(body: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document-content {NS}><office:body><office:text>{body}</office:text></office:body></office:document-content>"#
    )
}

fn styles(inner: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document-styles {NS}><office:styles>{inner}</office:styles></office:document-styles>"#
    )
}

#[test]
fn the_fixture_reads_as_its_markdown_source_does() {
    for bytes in [ODT, FODT] {
        let m = parse(bytes).unwrap();
        assert_eq!(
            values(&m, "//section::lemma"),
            ["Chapter I", "The old lady"]
        );
        assert_eq!(
            values(&m, "//section[::lemma = \"The old lady\"]:depth"),
            ["2"]
        );
        // The title and author paragraphs stand before the first
        // heading; the chapter's own paragraphs are in its section.
        assert_eq!(
            values(&m, "/section[1]/paragraph[1]::"),
            ["“Tom!” No answer. “Tom!” No answer."]
        );
        assert_eq!(
            values(&m, "//blockquote::"),
            ["Well, I lay if I get hold of you I’ll —"]
        );
        assert_eq!(
            values(&m, "//unordered-list[1]/unordered-item @| count"),
            ["2"]
        );
        assert_eq!(
            values(&m, "//unordered-list[1]/unordered-item[1]::"),
            ["a bullet"]
        );
        // The nested list's kind is the declared list style's:
        // pandoc's flat file restates no styles, so there it is
        // unordered by the rule.
        let nested = if bytes.starts_with(b"PK") {
            "ordered-list/ordered-item"
        } else {
            "unordered-list/unordered-item"
        };
        assert_eq!(
            values(
                &m,
                &format!("//unordered-list[1]/unordered-item[2]/{nested}::")
            ),
            ["nested one", "nested two"]
        );
        assert_eq!(
            values(&m, r#"//*<cell>[::lemma = "Age"]::"#),
            ["Age: 12", "Age: 10"]
        );
        // Notes: the callout at its offset in the paragraph, the
        // body at the document end, resolved both ways.
        assert_eq!(values(&m, "//*<noteref>->footnote @| count"), ["2"]);
        assert_eq!(
            values(&m, "*//footnote<note>::"),
            ["The first call.", "The second call, with emphasis."]
        );
        assert_eq!(
            values(&m, "//*<noteref>->footnote:: @| first"),
            ["The first call."]
        );
        // A character offset, as a token's: the curly quotes are
        // three bytes each, and it answered 10.
        assert_eq!(
            values(&m, "//*<noteref>->footnote | $-::at @| first"),
            ["6"]
        );
        // The link and the heading's bookmark.
        assert_eq!(
            values(&m, "//ref::target"),
            ["https://www.gutenberg.org/ebooks/74"]
        );
        assert_eq!(values(&m, "//ref::"), ["Gutenberg text"]);
        assert_eq!(values(&m, "//section[1]::onym"), ["chapter-i"]);
        // Emphasis and code from the character styles' declared
        // properties — the package declares them, the flat file
        // (pandoc's) names them only.
        if bytes.starts_with(b"PK") {
            // (a span stands outside the tree; the second is a
            // note's. With no token, an end leads to its block)
            assert_eq!(values(&m, "//emphasis @| count"), ["0"]);
            assert_eq!(values(&m, "*//emphasis::"), ["through", "emphasis"]);
            assert_eq!(values(&m, "*//emphasis[1]->start | :name"), ["paragraph"]);
            assert_eq!(values(&m, "*//code::"), ["code"]);
        } else {
            assert_eq!(values(&m, "*//emphasis @| count"), ["0"]);
        }
        // meta.xml under the head's keys (the flat file carries no
        // meta).
        if bytes.starts_with(b"PK") {
            assert_eq!(values(&m, "^::title"), ["The Adventures of Tom Sawyer"]);
            assert_eq!(values(&m, "^::author"), ["Mark Twain"]);
        }
    }
}

#[test]
fn the_package_declares_itself() {
    assert!(declares_text(ODT));
    assert!(!declares_text(FODT));
    assert!(!declares_text(b"not a zip"));
    let ods = {
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut cursor);
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("mimetype", opts).unwrap();
            z.write_all(b"application/vnd.oasis.opendocument.spreadsheet")
                .unwrap();
            z.finish().unwrap();
        }
        cursor.into_inner()
    };
    assert!(!declares_text(&ods));
    let e = match parse(&ods) {
        Err(e) => e.to_string(),
        Ok(_) => panic!("a spreadsheet read as text"),
    };
    assert!(e.contains("not an OpenDocument text"), "{e}");
}

#[test]
fn outline_levels_come_from_the_style_chain() {
    let st = styles(
        r#"<style:style style:name="Heading_20_1" style:family="paragraph" style:default-outline-level="1"/>
           <style:style style:name="MyTitle" style:family="paragraph" style:parent-style-name="Heading_20_1"/>
           <style:style style:name="Quotations" style:family="paragraph"/>
           <style:style style:name="FancyQuote" style:family="paragraph" style:parent-style-name="Quotations"/>"#,
    );
    let body = r#"<text:p text:style-name="MyTitle">Styled heading</text:p>
        <text:h text:outline-level="3">Direct heading</text:h>
        <text:p text:style-name="FancyQuote">Quoted one</text:p>
        <text:p text:style-name="Quotations">Quoted two</text:p>
        <text:p>Plain</text:p>"#;
    let b = blocks(&package(&content(body), &st, None)).unwrap();
    assert!(matches!(&b[0], Block::Heading { level: 1, lemma } if lemma == "Styled heading"));
    assert!(matches!(&b[1], Block::Heading { level: 3, lemma } if lemma == "Direct heading"));
    // Consecutive quote paragraphs share one blockquote.
    assert!(matches!(&b[2], Block::Open { .. }));
    assert!(matches!(&b[3], Block::Text { text } if text == "Quoted one"));
    assert!(matches!(&b[4], Block::Text { text } if text == "Quoted two"));
    assert!(matches!(&b[5], Block::Close { .. }));
    assert!(matches!(&b[6], Block::Paragraph { text } if text == "Plain"));
    assert_eq!(b.len(), 7);
}

/// The spaces a `text:s` counts are one space of the paragraph,
/// whatever the count, and none for a count of zero. (They were
/// written out before they were folded: a count of a thousand
/// million was a gigabyte asked of the machine, and the count below,
/// past what a text may hold, ended the process on a panic. The
/// review of 2026-12-17.)
#[test]
fn a_count_of_spaces_sizes_nothing() {
    let body = r#"<text:p>Sing,<text:s/>goddess,<text:s text:c="3"/>the<text:s text:c="0"/>wrath<text:s text:c="18446744073709551615"/>of<text:s text:c="4000000000"/>Achilles</text:p>"#;
    let b = blocks(&package(&content(body), &styles(""), None)).unwrap();
    assert_eq!(b.len(), 1);
    assert!(
        matches!(&b[0], Block::Paragraph { text } if text == "Sing, goddess, thewrath of Achilles"),
        "{:?}",
        b[0]
    );
}

#[test]
fn tracked_changes_read_as_the_accepted_view() {
    let body = r#"<text:tracked-changes>
          <text:changed-region text:id="ct1"><text:deletion><office:change-info><dc:creator>x</dc:creator></office:change-info><text:p>DELETED TEXT</text:p></text:deletion></text:changed-region>
          <text:changed-region text:id="ct2"><text:insertion><office:change-info><dc:creator>x</dc:creator></office:change-info></text:insertion></text:changed-region>
        </text:tracked-changes>
        <text:p>Before <text:change text:change-id="ct1"/><text:change-start text:change-id="ct2"/>inserted<text:change-end text:change-id="ct2"/> after.</text:p>"#;
    let b = blocks(&package(&content(body), &styles(""), None)).unwrap();
    assert_eq!(b.len(), 1);
    assert!(matches!(&b[0], Block::Paragraph { text } if text == "Before inserted after."));
}

#[test]
fn marks_refs_and_an_endnote() {
    let body = r##"<text:p>See <text:alphabetical-index-mark text:string-value="Aunt Polly"/>Polly<text:alphabetical-index-mark-start text:id="m1"/>Tom Sawyer<text:alphabetical-index-mark-end text:id="m1"/> in <text:bookmark-ref text:ref-name="chapter-i" text:reference-format="text">Chapter I</text:bookmark-ref>.<text:note text:id="e1" text:note-class="endnote"><text:note-citation>i</text:note-citation><text:note-body><text:p>An endnote.</text:p></text:note-body></text:note></text:p>
        <text:p><text:bookmark text:name="later"/>A later paragraph<text:reference-mark text:name="point"/> with a point.</text:p>
        <text:p>A <text:a xlink:href="#chapter-i|outline">heading link</text:a> and <text:a xlink:href="http://example.org/">an external one</text:a>.</text:p>
        <text:table-of-content><text:index-body><text:p>Generated contents line</text:p></text:index-body></text:table-of-content>"##;
    let m = parse(&package(&content(body), &styles(""), None)).unwrap();
    assert_eq!(
        values(&m, "//index-mark::term"),
        ["Aunt Polly", "Tom Sawyer"]
    );
    assert_eq!(values(&m, "//*<noteref>->endnote @| count"), ["1"]);
    assert_eq!(values(&m, "*//endnote<note>::"), ["An endnote."]);
    assert_eq!(
        values(&m, "//ref::target"),
        ["chapter-i", "chapter-i", "http://example.org/"]
    );
    assert_eq!(values(&m, "//ref[1]::"), ["Chapter I"]);
    assert_eq!(values(&m, "//paragraph[2]::onym"), ["later"]);
    assert_eq!(values(&m, "//anchor::onym"), ["point"]);
    // Three in the flow, one in the endnote's body, outside it.
    assert_eq!(values(&m, "//paragraph @| count"), ["3"]);
    assert_eq!(values(&m, "*//paragraph @| count"), ["4"]);
    assert_eq!(
        values(&m, "//paragraph[1]::"),
        ["See PollyTom Sawyer in Chapter I."]
    );
}

#[test]
fn head_from_meta() {
    let meta = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document-meta {NS}><office:meta><dc:title>War and Peace</dc:title><meta:initial-creator>Leo Tolstoy</meta:initial-creator><dc:description>A novel.</dc:description><dc:subject>Novels</dc:subject><meta:keyword>regency</meta:keyword><meta:keyword>manners</meta:keyword><dc:language>en-GB</dc:language></office:meta></office:document-meta>"#
    );
    let m = parse(&package(
        &content("<text:p>Well, Prince, so Genoa and Lucca are now just family estates of the Buonapartes.</text:p>"),
        &styles(""),
        Some(&meta),
    ))
    .unwrap();
    assert_eq!(values(&m, "^::title"), ["War and Peace"]);
    assert_eq!(values(&m, "^::author"), ["Leo Tolstoy"]);
    assert_eq!(values(&m, "^::description"), ["A novel."]);
    assert_eq!(values(&m, "^::tags"), ["regency, manners"]);
    // the record is verbatim (ruling 2026-11-14): every entry of
    // `office:meta` under the name the file writes, a name written
    // more than once a list; the language is the curated `::lang`
    assert_eq!(
        values(&m, "::head"),
        [concat!(
            r#"%("dc:title" = "War and Peace"; "meta:initial-creator" = "Leo Tolstoy"; "#,
            r#""dc:description" = "A novel."; "dc:subject" = "Novels"; "#,
            r#""meta:keyword" = @("regency"; "manners"); "dc:language" = "en-GB")"#
        )]
    );
    assert_eq!(values(&m, "::lang"), ["en-GB"]);
}

/// An OpenOffice.org 1.0 document (`.sxw`): the same reading under
/// the older vocabulary. It read as empty: the prose stands in
/// `office:body` itself (no `office:text`), a heading's depth is
/// `text:level`, a list says its kind in its element
/// (`text:unordered-list`, `text:ordered-list`), and a note names
/// its family in its (`text:footnote`, `text:endnote`).
#[test]
fn an_openoffice_1_0_document_reads_under_its_older_names() {
    let content = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE office:document-content PUBLIC "-//OpenOffice.org//DTD OfficeDocument 1.0//EN" "office.dtd">
<office:document-content xmlns:office="http://openoffice.org/2000/office" xmlns:style="http://openoffice.org/2000/style" xmlns:text="http://openoffice.org/2000/text" xmlns:table="http://openoffice.org/2000/table" office:class="text" office:version="1.0">
<office:automatic-styles/>
<office:body>
<text:sequence-decls><text:sequence-decl text:display-outline-level="0" text:name="Illustration"/></text:sequence-decls>
<text:h text:style-name="Heading 1" text:level="1">The Odyssey</text:h>
<text:p text:style-name="Standard">Tell me, Muse, of the man of many ways.<text:footnote text:id="ftn1"><text:footnote-citation>1</text:footnote-citation><text:footnote-body><text:p text:style-name="Footnote">Odysseus, son of Laertes.</text:p></text:footnote-body></text:footnote></text:p>
<text:h text:style-name="Heading 2" text:level="2">Ithaca</text:h>
<text:unordered-list text:style-name="L1"><text:list-item><text:p>the loom</text:p></text:list-item><text:list-item><text:p>the harbour</text:p></text:list-item></text:unordered-list>
<text:ordered-list><text:list-item><text:p>string the bow</text:p></text:list-item><text:list-item><text:p>shoot through the axes</text:p></text:list-item></text:ordered-list>
<text:p text:style-name="Standard">So the tale ends.<text:endnote text:id="edn1"><text:endnote-citation>i</text:endnote-citation><text:endnote-body><text:p>Or begins again.</text:p></text:endnote-body></text:endnote></text:p>
</office:body>
</office:document-content>"#;
    let styles = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-styles xmlns:office="http://openoffice.org/2000/office" xmlns:style="http://openoffice.org/2000/style" office:version="1.0"><office:styles/></office:document-styles>"#;
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut cursor);
        let opts = zip::write::SimpleFileOptions::default();
        z.start_file("mimetype", opts).unwrap();
        z.write_all(b"application/vnd.sun.xml.writer").unwrap();
        z.start_file("content.xml", opts).unwrap();
        z.write_all(content.as_bytes()).unwrap();
        z.start_file("styles.xml", opts).unwrap();
        z.write_all(styles.as_bytes()).unwrap();
        z.finish().unwrap();
    }
    let m = quarb_text_odt::parse(&cursor.into_inner()).unwrap();
    // the outline, by `text:level`
    assert_eq!(values(&m, "/section::lemma"), ["The Odyssey"]);
    assert_eq!(values(&m, "/section/section::lemma"), ["Ithaca"]);
    // the prose, the callouts out of it
    assert_eq!(
        values(&m, "//paragraph::"),
        [
            "Tell me, Muse, of the man of many ways.",
            "So the tale ends.",
        ]
    );
    // the lists, each of the kind its element says
    assert_eq!(
        values(&m, "//unordered-item::"),
        ["the loom", "the harbour"]
    );
    assert_eq!(
        values(&m, "//ordered-item::"),
        ["string the bow", "shoot through the axes"]
    );
    // the notes, each of its family, each reached from its callout
    assert_eq!(
        values(&m, "//*<deixis>->footnote::"),
        ["Odysseus, son of Laertes."]
    );
    assert_eq!(values(&m, "//*<deixis>->endnote::"), ["Or begins again."]);
    assert_eq!(values(&m, "//*<undef-ref> @| count"), ["0"]);
}

/// A callout's place counts characters of the paragraph's prose as it
/// reads, its white space folded.
/// (the user's words of 2026-11-27 on a callout's place: "make sure it
/// is the same offset that substr uses")
#[test]
fn a_callouts_place_counts_characters_after_folding() {
    let body = r##"<text:p> Μῆνιν<text:s text:c="2"/>ἄειδε<text:note text:id="f1" text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>On the wrath.</text:p></text:note-body></text:note> θεὰ.</text:p>"##;
    let m = parse(&package(&content(body), &styles(""), None)).unwrap();
    assert_eq!(values(&m, "//paragraph[1]::"), ["Μῆνιν ἄειδε θεὰ."]);
    assert_eq!(values(&m, "//*<noteref>->footnote | $-::at"), ["11"]);
    assert_eq!(
        values(
            &m,
            "//*<noteref> | .t(::) | ->footnote | .at($-::at) | $.t | substr(..($.at))"
        ),
        ["Μῆνιν ἄειδε"]
    );
}

/// One cell of an OpenDocument table.
fn odt_cell(attributes: &str, text: &str) -> String {
    format!("<table:table-cell{attributes}><text:p>{text}</text:p></table:table-cell>")
}

/// A cell that spans is repeated across its span (Readings, Tables
/// Denormalize into Lists; the specification's The Table: "spans
/// repeated across their cells"). OpenDocument declares both spans
/// on the cell and writes a covered place wherever it covers: those
/// are no cells of their rows. The spans were not read, and a
/// covered place was an empty cell, null in the table.
#[test]
fn a_spanning_cell_is_repeated_across_its_span() {
    let covered = "<table:covered-table-cell/>";
    let body = format!(
        "<table:table table:name=\"plays\"><table:table-column table:number-columns-repeated=\"3\"/>\
         <table:table-header-rows><table:table-row>{}{}{}</table:table-row></table:table-header-rows>\
         <table:table-row>{}{}{}</table:table-row>\
         <table:table-row>{}{}{covered}</table:table-row>\
         <table:table-row>{}{}{covered}</table:table-row>\
         <table:table-row>{}{}{}</table:table-row></table:table>",
        odt_cell("", "Title"),
        odt_cell("", "Year"),
        odt_cell("", "Genre"),
        odt_cell("", "Hamlet"),
        odt_cell("", "1600"),
        odt_cell(" table:number-rows-spanned=\"2\"", "tragedy"),
        odt_cell("", "Macbeth"),
        odt_cell("", "1606"),
        odt_cell("", "Twelfth Night"),
        odt_cell(" table:number-columns-spanned=\"2\"", "not dated"),
        odt_cell("", "The Tempest"),
        odt_cell("", "1611"),
        odt_cell("", "romance"),
    );
    let m = parse(&package(&content(&body), &styles(""), None)).unwrap();
    let cell = |row: u32, column: &str| {
        values(&m, &format!("//*<tabula> | # | cell({row}; \"{column}\")"))
    };
    assert_eq!(cell(1, "Genre"), ["tragedy"]);
    assert_eq!(cell(2, "Genre"), ["tragedy"]);
    assert_eq!(cell(3, "Year"), ["not dated"]);
    assert_eq!(cell(3, "Genre"), ["not dated"]);
    // the row span ends where a cell of its own stands again
    assert_eq!(cell(4, "Genre"), ["romance"]);
    // The rows hold the cells that are written: none under the row
    // span, one for the column span, named by its first column.
    assert_eq!(
        values(&m, "//*<row> | (//*<cell> @| count)"),
        ["3", "2", "2", "3"]
    );
    assert_eq!(
        values(&m, "//*<row>[2]//*<cell> | ::"),
        ["Title: Macbeth", "Year: 1606"]
    );
    assert_eq!(
        values(&m, "//*<row>[3]//*<cell> | ::lemma"),
        ["Title", "Year"]
    );
}

/// A header cell that spans columns names each of them, so a cell
/// below stands under its own column's name. And a covered place
/// that no span covers is the empty cell it always was.
#[test]
fn a_spanning_header_names_each_of_its_columns() {
    let covered = "<table:covered-table-cell/>";
    let body = format!(
        "<table:table table:name=\"plays\">\
         <table:table-header-rows><table:table-row>{}{covered}{}</table:table-row></table:table-header-rows>\
         <table:table-row>{}{covered}{}</table:table-row></table:table>",
        odt_cell(" table:number-columns-spanned=\"2\"", "Play"),
        odt_cell("", "Year"),
        odt_cell("", "Hamlet"),
        odt_cell("", "1600"),
    );
    let m = parse(&package(&content(&body), &styles(""), None)).unwrap();
    // (the empty place holds its column, and is no cell to read)
    assert_eq!(values(&m, "//*<cell> | ::"), ["Play: Hamlet", "Year: 1600"]);
    assert_eq!(values(&m, r#"//*<tabula> | # | cell(1; 3)"#), ["1600"]);
}

/// Where a caption paragraph goes (ruled 2026-12-21, lang's L54 and
/// L87, for Word and for OpenDocument alike): it is the lemma of the
/// table directly before it where that table has no caption
/// paragraph yet, and of the table directly after it otherwise. One
/// that no table takes stays a paragraph. The style declares the
/// paragraph a caption: `Caption` and the styles derived from it,
/// which is how LibreOffice and pandoc both write one. The table had
/// no lemma, and its caption was a paragraph.
#[test]
fn a_caption_paragraph_is_the_lemma_of_its_table() {
    let st = styles(
        r#"<style:style style:name="Caption" style:family="paragraph"/>
           <style:style style:name="TableCaption" style:family="paragraph" style:parent-style-name="Caption"/>
           <style:style style:name="Table" style:family="paragraph" style:parent-style-name="Caption"/>"#,
    );
    let table = |cell: &str| {
        format!(
            r#"<table:table table:name="T"><table:table-header-rows><table:table-row>
               <table:table-cell><text:p>Title</text:p></table:table-cell></table:table-row>
               </table:table-header-rows><table:table-row>
               <table:table-cell><text:p>{cell}</text:p></table:table-cell></table:table-row>
               </table:table>"#
        )
    };
    let caption =
        |style: &str, text: &str| format!(r#"<text:p text:style-name="{style}">{text}</text:p>"#);
    let body = [
        r#"<text:p>Before.</text:p>"#.to_string(),
        // above its table, as pandoc writes it
        caption("TableCaption", "Plays and their acts"),
        table("Hamlet"),
        // after a table that has its caption: the next table's, as
        // LibreOffice's Insert Caption writes it
        caption("Table", "Table 2: Poems"),
        table("Venus and Adonis"),
        // a caption that no table takes
        caption("Caption", "A caption no table takes"),
        r#"<text:p>Between.</text:p>"#.to_string(),
        // below its table
        table("Faust"),
        caption("Caption", "Below its table"),
        // between two tables: the one above has none, and takes it
        table("King Lear"),
        caption("Caption", "Between two tables"),
        table("Othello"),
    ]
    .concat();
    let m = parse(&package(&content(&body), &st, None)).unwrap();
    assert_eq!(
        values(&m, r#"//*<tabula> | ::lemma ?? "none""#),
        [
            "Plays and their acts",
            "Table 2: Poems",
            "Below its table",
            "Between two tables",
            "none"
        ]
    );
    assert_eq!(
        values(&m, "//paragraph::"),
        ["Before.", "A caption no table takes", "Between."]
    );
}
