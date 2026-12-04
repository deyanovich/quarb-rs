//! A UOF text at the doors: `text:` reads it in the Word reading's
//! vocabulary, `corpus:` its prose, `lit:` refuses naming it, and
//! the plain mount keeps its XML.
use std::path::{Path, PathBuf};

const DOC: &str = r#"<?xml version="1.0" encoding="UTF-8"?><uof:UOF xmlns:uof="http://schemas.uof.org/cn/2003/uof" xmlns:字="http://schemas.uof.org/cn/2003/uof-wordproc" uof:language="en" uof:version="1.0" uof:mimetype="vnd.uof.text"><uof:元数据><uof:标题>Anna Karenina</uof:标题><uof:创建者>Leo Tolstoy</uof:创建者></uof:元数据><uof:文字处理><字:主体><字:段落><字:段落属性><字:大纲级别>1</字:大纲级别></字:段落属性><字:句><字:文本串>Chapter 1</字:文本串></字:句></字:段落><字:段落><字:句><字:文本串>Happy families are all alike; every unhappy family is unhappy in its own way. Everything was in confusion in the Oblonskys' house.</字:文本串></字:句></字:段落></字:主体></uof:文字处理></uof:UOF>"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-uof-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("karenina.uot"), DOC).unwrap();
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
fn the_doors() {
    let dir = fixture("doors");
    assert_eq!(
        ok(&dir, &["/section::lemma", "text:karenina.uot"]),
        "Chapter 1"
    );
    assert_eq!(
        ok(&dir, &["^ | %(::title; ::author)", "text:karenina.uot"]),
        "%(title = \"Anna Karenina\"; author = \"Leo Tolstoy\")"
    );
    // The heading and two sentences; the title the file declares
    // is none (ruling 2026-11-15; it was a fourth).
    assert_eq!(
        ok(&dir, &["//sentence @| count", "corpus:karenina.uot"]),
        "3"
    );
    let (_, err, ok_) = qua(&dir, &["//paragraph @| count", "lit:karenina.uot"]);
    assert!(
        !ok_ && err.contains("a Uniform Office Format text"),
        "{err}"
    );
    // The plain mount keeps the XML: the Chinese names as written.
    assert_eq!(
        ok(
            &dir,
            &["//*[:name = \"字:文本串\"]:: @| first", "karenina.uot"]
        ),
        "Chapter 1"
    );
}

/// A UOF document whose 4096th byte falls inside a character is read
/// at the text doors. (The sniff cut its head there as a `str`, and
/// `text:`, `corpus:` and `lit:` aborted with a panic; the plain mount
/// reads the XML and never met it.)
#[test]
fn a_character_on_the_sniffs_cut_is_read() {
    let dir = fixture("cut");
    let open = r#"<?xml version="1.0" encoding="UTF-8"?><uof:UOF xmlns:uof="http://schemas.uof.org/cn/2003/uof"><!--"#;
    // 文 on bytes 4095 to 4097: the cut at 4096 is inside it
    let doc = format!("{open}{}文--></uof:UOF>", "x".repeat(4095 - open.len()));
    assert_eq!(doc.as_bytes()[4095], 0xE6);
    std::fs::write(dir.join("cut.uot"), doc).unwrap();
    assert_eq!(ok(&dir, &["//paragraph @| count", "text:cut.uot"]), "0");
    assert_eq!(ok(&dir, &["//paragraph @| count", "corpus:cut.uot"]), "0");
    assert_eq!(ok(&dir, &["/* | :name", "cut.uot"]), "uof:UOF");
}
