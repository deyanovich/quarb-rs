//! A DjVu scan at the text level: `text:scan.djvu` reads the text
//! layer under the outline; the plain mount points there.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-djvu-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("onegin.djvu"),
        include_bytes!("fixtures/onegin.djvu"),
    )
    .unwrap();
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
fn the_text_layer_under_the_outline() {
    let dir = fixture("text");
    assert_eq!(
        ok(&dir, &["/section::lemma", "text:onegin.djvu"]),
        "Глава первая\nГлава вторая"
    );
    assert_eq!(
        ok(&dir, &["/section[2]/section::lemma", "text:onegin.djvu"]),
        "Примечание"
    );
    assert_eq!(
        ok(
            &dir,
            &[
                "//line[2] | %(t = ::; :::page; :::x; :::y)",
                "text:onegin.djvu"
            ]
        ),
        "%(t = \"Мой дядя самых честных правил,\"; page = 1; x = 100; y = 180)"
    );
    assert_eq!(ok(&dir, &["//page @| count", "text:onegin.djvu"]), "3");
    assert_eq!(
        ok(&dir, &["//page[!:::text-layer]:::page", "text:onegin.djvu"]),
        "3"
    );
    assert_eq!(
        ok(&dir, &["^ | %(::title; ::author)", "text:onegin.djvu"]),
        "%(title = \"Евгений Онегин\"; author = \"Пушкин\")"
    );
    assert_eq!(
        ok(&dir, &["//paragraph[2]::", "text:onegin.djvu"]),
        "Мой дядя самых честных правил,\nКогда не в шутку занемог,"
    );
    // the plain mount names the reading
    let (_, err, ok) = qua(&dir, &["/*", "onegin.djvu"]);
    assert!(!ok);
    assert!(err.contains("text:onegin.djvu"), "{err}");
    // as one mount among others
    assert_eq!(
        ok_(&dir, &["/scan//line @| count", "scan=text:onegin.djvu"]),
        "5"
    );
}

fn ok_(dir: &Path, args: &[&str]) -> String {
    ok(dir, args)
}

/// The corpus reading needs prose, and a DjVu has zones of a page:
/// the refusal names the reading that works, as a PDF's and an OFD's
/// do. It answered "not valid UTF-8 at byte 24 … say its encoding
/// with ?encoding=LABEL", which names no way through.
#[test]
fn the_corpus_reading_points_at_the_text_reading() {
    let dir = fixture("corpus");
    let (out, err, ok) = qua(&dir, &["//sentence @| count", "corpus:onegin.djvu"]);
    assert!(!ok && out.is_empty(), "{out}");
    assert_eq!(
        err,
        "error SOURCE_NOT_OPENED (mount): mount 'corpus:onegin.djvu': corpus: needs a prose \
         reading, and a DjVu's is the zones of its pages — text:onegin.djvu reads them. Check \
         the source: qua man SOURCE_NOT_OPENED"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The other files that the text model alone reads are refused at a
/// plain mount as a DjVu is, with the reading that works. A `.doc`
/// or an `.hwp` answered "not valid UTF-8 at byte 0 … say its
/// encoding with ?encoding=LABEL" and an `.rtf` "parsing JSON".
#[test]
fn a_file_the_text_model_alone_reads_is_refused_at_a_plain_mount() {
    let dir = fixture("text-only");
    std::fs::write(
        dir.join("notes.doc"),
        "Plain text here.\n\nSecond paragraph.\n",
    )
    .unwrap();
    std::fs::write(dir.join("letter.rtf"), "{\\rtf1\\ansi A letter.\\par}").unwrap();
    std::fs::write(
        dir.join("report.hwp"),
        b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1 no real file",
    )
    .unwrap();
    // (and the marked-up texts that no plain reader takes, each of
    // which answered "parsing JSON")
    std::fs::write(
        dir.join("paper.tex"),
        "\\section{Anger}\nSing, O goddess.\n",
    )
    .unwrap();
    std::fs::write(dir.join("paper.rst"), "Anger\n=====\n\nSing, O goddess.\n").unwrap();
    std::fs::write(dir.join("paper.org"), "* Anger\nSing, O goddess.\n").unwrap();
    std::fs::write(dir.join("paper.dj"), "# Anger\n\nSing, O goddess.\n").unwrap();
    std::fs::write(
        dir.join("refs.bib"),
        "@book{homer, title = {Iliad}, author = {Homer}, year = {1900}}\n",
    )
    .unwrap();
    // (the text model reads a `.tex` and a `.bib` by readers of
    // their own; a reStructuredText, an Org and a Djot file it reads
    // as plain prose, and the koine reads their markup, so those
    // three are pointed at `koine:`)
    for (file, what, model, reading) in [
        ("notes.doc", "a .doc file", "the text model", "text"),
        ("letter.rtf", "an .rtf file", "the text model", "text"),
        ("report.hwp", "an .hwp file", "the text model", "text"),
        ("paper.tex", "a .tex file", "the text model", "text"),
        ("refs.bib", "a .bib file", "the text model", "text"),
        ("paper.rst", "an .rst file", "the koine", "koine"),
        ("paper.org", "an .org file", "the koine", "koine"),
        ("paper.dj", "a .dj file", "the koine", "koine"),
    ] {
        let (out, err, ok) = qua(&dir, &["//* @| count", file]);
        assert!(!ok && out.is_empty(), "{file}: {out}");
        assert_eq!(
            err,
            format!(
                "error SOURCE_NOT_OPENED (mount): mount '{file}': {what} reads through {model} \
                 — {reading}:{file}. Check the source: qua man SOURCE_NOT_OPENED"
            ),
            "{file}"
        );
    }
    // the reading named for the three reads their markup, a section
    // and its paragraph, where `text:` reads two paragraphs
    for file in ["paper.rst", "paper.org", "paper.dj"] {
        assert_eq!(
            ok(&dir, &["//* | :kind", &format!("koine:{file}")]),
            "section\nparagraph",
            "{file}"
        );
    }
    assert_eq!(ok(&dir, &["//* | :kind", "text:refs.bib"]), "bib");
    // the reading it names reads, and so does the notation named
    assert_eq!(ok(&dir, &["//paragraph @| count", "text:notes.doc"]), "2");
    assert_eq!(
        ok(&dir, &["//paragraph @| count", "notes.doc?format=text"]),
        "2"
    );
    assert_eq!(ok(&dir, &["//paragraph::", "text:letter.rtf"]), "A letter.");
    // a file that is not there is said to be not there
    let (_, err, ok_) = qua(&dir, &["//* @| count", "nosuch.doc"]);
    assert!(
        !ok_ && err.starts_with(
            "error SOURCE_NOT_OPENED (mount): mount 'nosuch.doc': reading nosuch.doc: "
        ),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
