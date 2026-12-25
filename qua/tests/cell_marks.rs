//! A mark met in a cell of a table is the cell's, under the literary
//! reading as under the text reading: a span, a milestone, a parsed
//! token and a declared sentence, with a callout beside it or with
//! none. (Readings, The Apparatus: "the edge leaves the node the
//! callout stands in, or a token of it, and never a neighbouring
//! block"; The Literary Reading: a span's ends are "the span's place
//! in its block's text".)
//!
//! The cell was told only where a callout was among its marks. With
//! none, the marks were filed on the flow block before the table,
//! each with the place it has in the cell: a span read a stretch of
//! another paragraph, a milestone led to a word of it, and a
//! declared sentence whose end fell inside a character of that
//! paragraph ended the process on a panic. (The review of
//! 2026-12-17, text B2.)

use std::path::{Path, PathBuf};

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("qua-cell-marks-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn tei(dir: &Path, name: &str, body: &str) {
    std::fs::write(
        dir.join(name),
        format!(
            "<TEI xmlns=\"http://www.tei-c.org/ns/1.0\">\n<text><body>\n{body}\n</body></text></TEI>\n"
        ),
    )
    .unwrap();
}

fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim_end().to_string(),
        String::from_utf8_lossy(&out.stderr).trim_end().to_string(),
        out.status.success(),
    )
}

fn answer(dir: &Path, query: &str, target: &str) -> String {
    let (out, err, ok) = qua(dir, &[query, target]);
    assert!(ok, "{query} over {target}: {err}");
    out
}

const SPANS: &str =
    r#"^\*<span> | %(:name; t = ::; :::start; :::end; ::prosopon; s = (->start::))"#;

#[test]
fn a_span_and_a_milestone_of_a_cell_are_the_cells() {
    let dir = scratch("cell");
    tei(
        &dir,
        "w.xml",
        "<p>Sing, goddess, the wrath of Achilles.</p>\n\
         <table><row><cell>The poet <persName ref=\"#homer\">Homer</persName></cell>\
         <cell><milestone unit=\"page\" n=\"7\"/>Iliad</cell></row></table>\n\
         <p>After the table.</p>",
    );
    // the name is the cell's word, at its place in the cell's text
    // (it was `dess,`, characters 9 to 14 of the paragraph before)
    assert_eq!(
        answer(&dir, SPANS, "lit:w.xml"),
        r#"%(name = "annotation"; t = "Homer"; start = 9; end = 14; prosopon = "homer"; s = "Homer")"#
    );
    assert_eq!(
        answer(
            &dir,
            "//token[::prosopon] | %(t = ::; ::prosopon)",
            "lit:w.xml"
        ),
        r#"%(t = "Homer"; prosopon = "homer")"#
    );
    // the page begins at the cell's first word (it began at `Sing`,
    // and every word of the text before the table stood on page 7)
    assert_eq!(
        answer(
            &dir,
            r#"^\*<scheme>/* | %(:name; to = (->milestone::))"#,
            "lit:w.xml"
        ),
        r#"%(name = "7"; to = "Iliad")"#
    );
    assert_eq!(
        answer(&dir, r#"//token[:: = "Sing"]::milestone"#, "lit:w.xml"),
        "null"
    );
    assert_eq!(
        answer(&dir, "//token[::milestone]::", "lit:w.xml"),
        "Iliad\nAfter\nthe\ntable\n."
    );
}

#[test]
fn a_span_of_a_cell_stands_in_it_with_a_callout_beside_it_or_with_none() {
    let dir = scratch("callout");
    let table = |cell: &str| {
        format!(
            "<p>Sing, goddess, the wrath of Achilles.</p>\n\
             <table><row><cell>Poet</cell><cell>Work</cell></row>\
             <row><cell>Homer</cell><cell>{cell}</cell></row></table>\n\
             <p>After the table.</p>"
        )
    };
    tei(
        &dir,
        "a.xml",
        &table("the <hi rend=\"italic\">Iliad</hi> entire"),
    );
    tei(
        &dir,
        "b.xml",
        &table("the <hi rend=\"italic\">Iliad</hi> entire<note>A note in the cell.</note>"),
    );
    let stands =
        r#"%(name = "emphasis"; t = "Iliad"; start = 4; end = 9; prosopon = null; s = "Iliad")"#;
    // (alone it was `, god` of the paragraph before the table)
    assert_eq!(answer(&dir, SPANS, "lit:a.xml"), stands);
    assert_eq!(answer(&dir, SPANS, "lit:b.xml"), stands);
}

#[test]
fn a_sentence_declared_in_a_cell_is_the_cells() {
    let dir = scratch("sentence");
    // the declared sentence is two bytes of its cell, and its end
    // fell inside the second character of the paragraph before
    tei(
        &dir,
        "s.xml",
        "<p>θεὸς ἦν ὁ λόγος.</p>\n\
         <table><row><cell><s xml:id=\"s4\">ὦ</s></cell><cell>δύο</cell></row></table>",
    );
    assert_eq!(
        answer(&dir, "//sentence | %(t = ::; ::id)", "lit:s.xml"),
        "%(t = \"θεὸς ἦν ὁ λόγος.\"; id = null)\n\
         %(t = \"ὦ\"; id = \"s4\")\n\
         %(t = \"δύο\"; id = null)"
    );
}

#[test]
fn a_milestone_alone_in_a_cell_stands_where_the_next_text_begins() {
    let dir = scratch("alone");
    tei(
        &dir,
        "m.xml",
        "<p>Sing, goddess.</p>\n\
         <table><row><cell>Homer</cell><cell><milestone unit=\"page\" n=\"8\"/></cell>\
         <cell>Iliad</cell></row>\
         <row><cell>Dante</cell><cell><milestone unit=\"page\" n=\"9\"/></cell></row></table>\n\
         <p>After the table.</p>",
    );
    assert_eq!(
        answer(
            &dir,
            r#"^\*<scheme>/* | %(:name; to = (->milestone::))"#,
            "lit:m.xml"
        ),
        "%(name = \"8\"; to = \"Iliad\")\n%(name = \"9\"; to = \"After\")"
    );
    assert_eq!(
        answer(&dir, r#"//token[:: = "Dante"]::milestone"#, "lit:m.xml"),
        "8"
    );
}
