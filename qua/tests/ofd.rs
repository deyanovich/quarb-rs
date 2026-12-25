//! An OFD package at the doors: `text:` reads the pages' lines under
//! the outline; `corpus:`, `koine:` and `lit:` refuse naming it; the
//! plain mount opens the package as a zip of XML.
use std::io::Write;
use std::path::{Path, PathBuf};

const NS: &str = r#"xmlns:ofd="http://www.ofdspec.org/2016""#;

fn package() -> Vec<u8> {
    let entry = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><ofd:OFD {NS} Version="1.0" DocType="OFD"><ofd:DocBody><ofd:DocInfo><ofd:Title>Anna Karenina</ofd:Title><ofd:Author>Leo Tolstoy</ofd:Author></ofd:DocInfo><ofd:DocRoot>Doc_0/Document.xml</ofd:DocRoot></ofd:DocBody></ofd:OFD>"#
    );
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><ofd:Document {NS}><ofd:CommonData><ofd:PageArea><ofd:PhysicalBox>0 0 210 297</ofd:PhysicalBox></ofd:PageArea><ofd:MaxUnitID>9</ofd:MaxUnitID></ofd:CommonData><ofd:Pages><ofd:Page ID="1" BaseLoc="Pages/Page_0/Content.xml"/></ofd:Pages><ofd:Outlines><ofd:OutlineElem Title="Part One"><ofd:Actions><ofd:Action Event="CLICK"><ofd:Goto><ofd:Dest Type="XYZ" PageID="1" Top="20"/></ofd:Goto></ofd:Action></ofd:Actions></ofd:OutlineElem></ofd:Outlines><ofd:Attachments>Attachs/Attachments.xml</ofd:Attachments></ofd:Document>"#
    );
    let page = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><ofd:Page {NS}><ofd:Content><ofd:Layer ID="2"><ofd:TextObject ID="3" Boundary="30 10 60 5" Font="1" Size="3.5"><ofd:TextCode X="0" Y="4">Anna Karenina</ofd:TextCode></ofd:TextObject><ofd:TextObject ID="4" Boundary="30 20 60 5" Font="1" Size="3.5"><ofd:TextCode X="0" Y="4">Chapter 1</ofd:TextCode></ofd:TextObject><ofd:TextObject ID="5" Boundary="30 30 90 5" Font="1" Size="3.5"><ofd:TextCode X="0" Y="4">Happy families are all alike;</ofd:TextCode></ofd:TextObject></ofd:Layer></ofd:Content></ofd:Page>"#
    );
    let attachments = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><ofd:Attachments {NS}><ofd:Attachment ID="8" Name="notes" Format="xml"><ofd:FileLoc>notes.xml</ofd:FileLoc></ofd:Attachment></ofd:Attachments>"#
    );
    let notes = r#"<?xml version="1.0" encoding="UTF-8"?><notes><note>Pokrovskoe</note></notes>"#;
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, body) in [
        ("OFD.xml", entry.as_str()),
        ("Doc_0/Document.xml", document.as_str()),
        ("Doc_0/Pages/Page_0/Content.xml", page.as_str()),
        ("Doc_0/Attachs/Attachments.xml", attachments.as_str()),
        ("Doc_0/Attachs/notes.xml", notes),
    ] {
        w.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(body.as_bytes()).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-ofd-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("karenina.ofd"), package()).unwrap();
    dir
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
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let (out, err, ok) = qua(dir, args);
    assert!(ok, "{args:?}: {err}");
    out
}

#[test]
fn the_text_level_reads_lines_under_the_outline() {
    let dir = fixture("text");
    assert_eq!(
        ok(&dir, &["/section::lemma", "text:karenina.ofd"]),
        "Part One"
    );
    assert_eq!(ok(&dir, &["/line::", "text:karenina.ofd"]), "Anna Karenina");
    assert_eq!(
        ok(&dir, &["/section/line::", "text:karenina.ofd"]),
        "Chapter 1\nHappy families are all alike;"
    );
    assert_eq!(
        ok(
            &dir,
            &["//line[2] | %(:::page; :::x; :::y)", "text:karenina.ofd"]
        ),
        "%(page = 1; x = 30_mm; y = 20_mm)"
    );
    assert_eq!(
        ok(&dir, &["^ | %(::title; ::author)", "text:karenina.ofd"]),
        "%(title = \"Anna Karenina\"; author = \"Leo Tolstoy\")"
    );
}

#[test]
fn the_other_doors_refuse_naming_the_reading() {
    let dir = fixture("doors");
    let (_, err, ok) = qua(&dir, &["//paragraph @| count", "corpus:karenina.ofd"]);
    assert!(
        !ok && err.contains("text:karenina.ofd reads its lines"),
        "{err}"
    );
    let (_, err, ok) = qua(&dir, &["//paragraph @| count", "lit:karenina.ofd"]);
    assert!(!ok && err.contains("text:karenina.ofd reads"), "{err}");
    let (_, err, ok) = qua(&dir, &["//paragraph @| count", "koine:karenina.ofd"]);
    assert!(!ok && err.contains("text:karenina.ofd"), "{err}");
}

#[test]
fn the_plain_mount_is_the_package() {
    let dir = fixture("mount");
    // The zip's members, the XML grafted: the attachment reads as
    // XML under the document, the signatures would too.
    assert_eq!(ok(&dir, &["/* | :name", "karenina.ofd"]), "OFD.xml\nDoc_0");
    assert_eq!(
        ok(&dir, &["/Doc_0/Attachs/notes.xml//note::", "karenina.ofd"]),
        "Pokrovskoe"
    );
    assert_eq!(
        ok(
            &dir,
            &["/OFD.xml//*[:name = \"ofd:DocRoot\"]::", "karenina.ofd"]
        ),
        "Doc_0/Document.xml"
    );
}

/// A line prints as its path, as a node does on every mount (spec:
/// Provenance of a Value, "No source prints a node otherwise: what a
/// source knows of a node beside its path … is read by a key"). Until
/// 0.78 a line printed as `p1:y24`, and the path its provenance
/// answered had no ordinal, so the two lines of the section were one
/// address.
#[test]
fn a_line_prints_as_its_path() {
    let dir = fixture("path");
    assert_eq!(
        ok(&dir, &["--reproducible", "//*", "text:karenina.ofd"]),
        "/line\n/section\n/section/line[1]\n/section/line[2]"
    );
    assert_eq!(
        ok(
            &dir,
            &["--reproducible", "//line:provenance", "k=text:karenina.ofd"]
        ),
        "?k:/line\n\
         ?k:/section/line[1]\n\
         ?k:/section/line[2]"
    );
    assert_eq!(
        ok(
            &dir,
            &[
                "--reproducible",
                "//line | %(me = $$_)",
                "text:karenina.ofd"
            ]
        ),
        "%(me = /line)\n%(me = /section/line[1])\n%(me = /section/line[2])"
    );
    // the page and the place of a line are read by their keys
    assert_eq!(
        ok(
            &dir,
            &[
                "--reproducible",
                "/section/line[2] | %(:::page; :::x; :::y)",
                "text:karenina.ofd"
            ]
        ),
        "%(page = 1; x = 30_mm; y = 30_mm)"
    );
    // and the printed locator is a query that finds the line again
    assert_eq!(
        ok(
            &dir,
            &["--reproducible", "/section/line[2]", "text:karenina.ofd"]
        ),
        "/section/line[2]"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
