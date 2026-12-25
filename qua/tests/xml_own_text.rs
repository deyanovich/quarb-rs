//! An element's own text under the empty name (the user's ruling of
//! 2026-12-23 on IM44; spec: Value Commands, Encodings and digests).
//! `decode(xml)` reads an element that has attributes or child
//! elements as a record, and the element's own text stands in it
//! under the empty name, where a node's default projection stands in
//! the node's record: `%("@currency" = "EUR"; "" = "12.50")`. `| xml`
//! reads a field under the empty name as the element's text, so it
//! "writes such a record back as it was read". The attribute keeps
//! its `@` in both.
//!
//! His words: "I believe the default projection fits the value in
//! HTML/XML better: %("@currency" = "EUR"; "" = "12.50")".
//!
//! Until 0.80 the text stood under `#text` in what `decode(xml)`
//! answered, and `| xml` wrote a field under the empty name as a
//! child named `item`. A record that still holds `#text` is refused
//! by `| xml` in a sentence that names the empty name.

use std::path::{Path, PathBuf};

/// A price, a line of verse with elements in its text, and a book.
const PRICE: &str = r#"<price currency="EUR">12.50</price>"#;
const LINE: &str =
    r#"<line n="1">Sing, <b>goddess</b>, the wrath of <name>Achilles</name>, son of Peleus</line>"#;
const BOOK: &str =
    r#"<book id="1"><title>The Iliad</title><price currency="EUR">12.50</price></book>"#;
const SHELF: &str =
    r#"<shelf><book id="1">The Iliad</book><book id="2">The Odyssey</book></shelf>"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-xml-text-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("price.xml"), PRICE).unwrap();
    dir
}

/// Standard output without its last line end, standard error
/// trimmed, and whether the run succeeded.
fn run(dir: &Path, args: &[&str]) -> (String, String, bool) {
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
fn answer(dir: &Path, args: &[&str]) -> String {
    let (out, err, good) = run(dir, args);
    assert!(good, "{args:?}: {err}");
    assert_eq!(err, "", "{args:?}");
    out
}

/// What a run that is refused says, with nothing printed.
fn refused(dir: &Path, args: &[&str]) -> String {
    let (out, err, good) = run(dir, args);
    assert!(!good, "{args:?}: {out}");
    assert_eq!(out, "", "{args:?}");
    err
}

/// The calculation that reads `text` with `decode(xml)`: the text as
/// a quoted literal, its quotes escaped. It is run with no source.
fn read(text: &str) -> String {
    format!(
        "= \"{}\" | decode(xml)",
        text.replace('\\', "\\\\").replace('"', "\\\"")
    )
}

/// The refusal of a record that holds the name the text stood under
/// until 0.80, as the tool prints it.
const RETIRED: &str = "error REFUSED (query): refused: the field \"#text\" of a record handed to \
                       '| xml' is retired: an element's own text is the field under the empty \
                       name, as decode(xml) answers it, %(\"@currency\" = \"EUR\"; \"\" = \"12.50\")";

/// An element with an attribute and a text: the attribute behind
/// `@`, the text under the empty name, after it. The field is read
/// by that name, and a text that is white space alone is no field.
#[test]
fn decode_xml_answers_an_elements_own_text_under_the_empty_name() {
    let d = fixture("decode");
    let price = read(PRICE);
    assert_eq!(
        answer(&d, &[&price]),
        r#"%("@currency" = "EUR"; "" = "12.50")"#
    );
    assert_eq!(
        answer(&d, &["--json", &price]),
        r#"[{"@currency": "EUR", "": "12.50"}]"#
    );
    assert_eq!(
        answer(&d, &[&format!("{price} | keys")]),
        r#"@("@currency"; "")"#
    );
    assert_eq!(answer(&d, &[&format!(r#"{price} | $_:"""#)]), "12.50");
    assert_eq!(
        answer(&d, &[&format!(r#"{price} | $_:"@currency""#)]),
        "EUR"
    );
    // an element below: its own record, its text under the same name
    assert_eq!(
        answer(&d, &[&read(BOOK)]),
        r#"%("@id" = "1"; title = "The Iliad"; price = %("@currency" = "EUR"; "" = "12.50"))"#
    );
    // elements of one name are a list, each with its text
    assert_eq!(
        answer(&d, &["--json", &read(SHELF)]),
        r#"[{"book": [{"@id": "1", "": "The Iliad"}, {"@id": "2", "": "The Odyssey"}]}]"#
    );
    // an entity is resolved in the text
    assert_eq!(
        answer(
            &d,
            &[&read(r#"<title lang="en">Homer &amp; Hesiod</title>"#)]
        ),
        r#"%("@lang" = "en"; "" = "Homer & Hesiod")"#
    );
    // white space alone is no text: the record has no such field
    assert_eq!(
        answer(&d, &[&read(r#"<title lang="grc"> </title>"#)]),
        r#"%("@lang" = "grc")"#
    );
    assert_eq!(
        answer(
            &d,
            &[&read(
                "<book id=\"1\">\n  <title>The Iliad</title>\n</book>"
            )]
        ),
        r#"%("@id" = "1"; title = "The Iliad")"#
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `| xml` reads a field under the empty name as the element's
/// text, where it wrote a child named `item` until 0.80: beside an
/// attribute, alone, in an element below, in each item of a list.
/// The text is escaped as a text is, and stands where its field
/// stands among the others.
#[test]
fn xml_reads_the_field_under_the_empty_name_as_the_elements_text() {
    let d = fixture("write");
    let written = |record: &str| answer(&d, &[&format!("= {record} | xml")]);
    assert_eq!(
        written(r#"%("@currency" = "EUR"; "" = "12.50")"#),
        r#"<item currency="EUR">12.50</item>"#
    );
    assert_eq!(written(r#"%("" = "12.50")"#), "<item>12.50</item>");
    assert_eq!(
        written(r#"%(price = %("@currency" = "EUR"; "" = "12.50"))"#),
        r#"<item><price currency="EUR">12.50</price></item>"#
    );
    assert_eq!(
        written(
            r#"%(book = @(%("@id" = "1"; "" = "The Iliad"); %("@id" = "2"; "" = "The Odyssey")))"#
        ),
        r#"<item><book id="1">The Iliad</book><book id="2">The Odyssey</book></item>"#
    );
    assert_eq!(
        written(r#"%("" = "a < b & c")"#),
        "<item>a &lt; b &amp; c</item>"
    );
    assert_eq!(
        written(r#"%("" = "Sing, "; b = "goddess")"#),
        "<item>Sing, <b>goddess</b></item>"
    );
    assert_eq!(
        written(r#"%(title = "The Iliad"; "" = "Sing, goddess")"#),
        "<item><title>The Iliad</title>Sing, goddess</item>"
    );
    // a number is written as it prints
    assert_eq!(written(r#"%("" = 12.5)"#), "<item>12.5</item>");
    let _ = std::fs::remove_dir_all(&d);
}

/// Mixed content keeps the shape it had under `#text`: the reader
/// answers the element's texts as one text, after the child
/// elements, so the place of a text among the elements is not kept,
/// and the writer sets the text where its field stands. What is
/// written is read back as the same record.
#[test]
fn mixed_content_keeps_its_shape_under_the_empty_name() {
    let d = fixture("mixed");
    let line = read(LINE);
    assert_eq!(
        answer(&d, &[&line]),
        r#"%("@n" = "1"; b = "goddess"; name = "Achilles"; "" = "Sing, , the wrath of , son of Peleus")"#
    );
    assert_eq!(
        answer(&d, &[&format!("{line} | xml")]),
        r#"<item n="1"><b>goddess</b><name>Achilles</name>Sing, , the wrath of , son of Peleus</item>"#
    );
    assert_eq!(
        answer(&d, &[&format!("{line} | xml | decode(xml)")]),
        answer(&d, &[&line])
    );
    // the text is kept as written, its white space with it
    assert_eq!(
        answer(&d, &[&read("<p>  Sing  <b>goddess</b>  </p>")]),
        r#"%(b = "goddess"; "" = "  Sing    ")"#
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// An element with a text alone is that text, and no record: there
/// is no field to stand under a name. An empty element is the empty
/// text, and with an attribute the record of its attributes, with no
/// field for a text it does not have.
#[test]
fn a_text_alone_and_an_empty_element_are_as_they_were() {
    let d = fixture("alone");
    let title = read("<title>The Iliad</title>");
    assert_eq!(answer(&d, &[&title]), "The Iliad");
    assert_eq!(answer(&d, &[&format!("{title} | type")]), "text");
    assert_eq!(
        answer(&d, &[&format!("{title} | xml")]),
        "<item>The Iliad</item>"
    );
    for empty in ["<book/>", "<book></book>"] {
        let book = read(empty);
        assert_eq!(answer(&d, &[&book]), "", "{empty}");
        assert_eq!(answer(&d, &["--json", &book]), r#"[""]"#, "{empty}");
        assert_eq!(
            answer(&d, &[&format!("{book} | xml")]),
            "<item></item>",
            "{empty}"
        );
    }
    for empty in [r#"<book id="1"/>"#, r#"<book id="1"></book>"#] {
        let book = read(empty);
        assert_eq!(answer(&d, &[&book]), r#"%("@id" = "1")"#, "{empty}");
        assert_eq!(
            answer(&d, &[&format!("{book} | xml")]),
            r#"<item id="1"></item>"#,
            "{empty}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// The round trip: what `decode(xml)` reads, `| xml` writes back,
/// and the text written is read as the same record again. The name
/// of the outermost element is not in the record, so it is written
/// as `item`.
#[test]
fn what_decode_xml_reads_xml_writes_back() {
    let d = fixture("round");
    for (text, written) in [
        (PRICE, r#"<item currency="EUR">12.50</item>"#),
        (
            BOOK,
            r#"<item id="1"><title>The Iliad</title><price currency="EUR">12.50</price></item>"#,
        ),
        (
            SHELF,
            r#"<item><book id="1">The Iliad</book><book id="2">The Odyssey</book></item>"#,
        ),
        (
            "<shelf><book>The Iliad</book><book>The Odyssey</book></shelf>",
            "<item><book>The Iliad</book><book>The Odyssey</book></item>",
        ),
    ] {
        let record = read(text);
        assert_eq!(answer(&d, &[&format!("{record} | xml")]), written, "{text}");
        // read again: the same record, and written again the same text
        assert_eq!(
            answer(&d, &[&format!("{record} | xml | decode(xml)")]),
            answer(&d, &[&record]),
            "{text}"
        );
        assert_eq!(
            answer(&d, &[&format!("{record} | xml | decode(xml) | xml")]),
            written,
            "{text}"
        );
    }
    // a record written by hand is read back as it was written
    assert_eq!(
        answer(
            &d,
            &[r#"= %("@currency" = "EUR"; "" = "12.50") | xml | decode(xml)"#]
        ),
        r#"%("@currency" = "EUR"; "" = "12.50")"#
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A record that still holds `#text`, the name the text stood under
/// until 0.80, is refused by `| xml` in a sentence that names the
/// empty name: beside an attribute, alone, in an element below, in
/// an item of a list, and beside a field under the empty name.
/// Nothing is written: neither a tag of that name nor a child named
/// `item`.
#[test]
fn a_record_that_still_holds_the_retired_name_is_refused() {
    let d = fixture("retired");
    for record in [
        r##"%("@currency" = "EUR"; "#text" = "12.50")"##,
        r##"%("#text" = "12.50")"##,
        r##"%(price = %("@currency" = "EUR"; "#text" = "12.50"))"##,
        r##"@(%("" = "a"); %("#text" = "b"))"##,
        r##"%("@currency" = "EUR"; "" = "12.50"; "#text" = "x")"##,
    ] {
        assert_eq!(
            refused(&d, &[&format!("= {record} | xml")]),
            RETIRED,
            "{record}"
        );
    }
    // the reader answers no such name any more, so what it reads is
    // taken: a read of the old name finds no field
    let (out, err, good) = run(&d, &[&format!(r##"{} | $_:"#text""##, read(PRICE))]);
    assert!(good, "{err}");
    assert_eq!(out, "null");
    assert!(
        err.starts_with(
            "warning UNKNOWN_FIELD (:#text): no record read here has the field '#text'"
        ),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The record of a node's properties, `| %`, is as it was: the
/// default projection under the empty name, the attribute bare. The
/// writer reads its field under the empty name as the text too.
#[test]
fn the_record_of_a_nodes_properties_is_written_with_its_text() {
    let d = fixture("node");
    assert_eq!(
        answer(&d, &["/price | %", "price.xml"]),
        r#"%("" = "12.50"; currency = "EUR")"#
    );
    assert_eq!(
        answer(&d, &["/price | % | xml", "price.xml"]),
        "<item>12.50<currency>EUR</currency></item>"
    );
    let _ = std::fs::remove_dir_all(&d);
}
