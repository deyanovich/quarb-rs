//! A kaiv file's first line decides its form, whatever its name says
//! (the user's ruling of 2026-12-05, AS93): `.!kaiv` is a document as
//! it is written, `.!daiv` the canonical form, `.!raiv` the
//! relational one. A file whose first line declares none is refused,
//! and the refusal names the line and the extension.
//!
//! What it mends: `qua --kaiv … > out.daiv` writes a written document
//! (`.!kaiv`), and a query over `out.daiv` then answered nothing, with
//! no word, where the same bytes named `out.kaiv` answered.

use std::path::{Path, PathBuf};

const SHELF: &str = r#"{"books": [{"title": "Faust", "year": 1808},
 {"title": "Candide", "year": 1759}, {"title": "Don Quixote", "year": 1605}]}"#;

const CANONICAL: &str = ".!daiv\n!str'/@hosts/0::name=web-01\n!int'/@hosts/0::ram_gb=64\n";

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-kaivform-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("shelf.json"), SHELF).unwrap();
    dir
}

/// `qua` in `dir` over `args`, with `input` on standard input:
/// standard output and standard error, each trimmed, and whether the
/// run succeeded.
fn qua(dir: &Path, args: &[&str], input: &str) -> (String, String, bool) {
    use std::io::Write as _;
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

/// An export is a source for the next query under either name.
#[test]
fn an_export_mounts_again_whatever_it_is_saved_as() {
    let d = fixture("export");
    let (export, err, ok) = qua(
        &d,
        &[
            "--kaiv",
            "--reproducible",
            "/books/* | %(t = ::title; y = ::year)",
            "shelf.json",
        ],
        "",
    );
    assert!(ok, "{err}");
    assert!(export.starts_with(".!kaiv"), "{export}");
    for name in ["out.kaiv", "out.daiv", "out.raiv"] {
        std::fs::write(d.join(name), format!("{export}\n")).unwrap();
        let (out, err, ok) = qua(&d, &["/@results/*::t", name], "");
        assert!(ok, "{name}: {err}");
        assert_eq!(out, "Faust\nCandide\nDon Quixote", "{name}");
    }
    // and on standard input, under either notation's word
    for word in ["kaiv", "daiv"] {
        let (out, err, ok) = qua(
            &d,
            &["--format", word, "/@results/* @| count"],
            &format!("{export}\n"),
        );
        assert!(ok, "{word}: {err}");
        assert_eq!(out, "3", "{word}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// The canonical form reads under the written form's name too.
#[test]
fn a_canonical_document_reads_under_any_name() {
    let d = fixture("canonical");
    for name in ["hosts.daiv", "hosts.kaiv"] {
        std::fs::write(d.join(name), CANONICAL).unwrap();
        let (out, err, ok) = qua(&d, &["/@hosts/0 | %(::name; ::ram_gb)", name], "");
        assert!(ok, "{name}: {err}");
        assert_eq!(out, r#"%(name = "web-01"; ram_gb = 64)"#, "{name}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// No declaration: a refusal that names the line and the extension.
#[test]
fn a_file_that_declares_no_form_is_refused() {
    let d = fixture("undeclared");
    std::fs::write(d.join("bare.daiv"), "!int'/cfg::port=8080\n").unwrap();
    std::fs::write(d.join("bare.kaiv"), "port=8080\n").unwrap();
    let (out, err, ok) = qua(&d, &["/cfg::port", "bare.daiv"], "");
    assert!(!ok && out.is_empty(), "{out}");
    assert_eq!(
        err,
        "error SOURCE_NOT_OPENED (mount): mount 'bare.daiv': the first line, \
         '!int'/cfg::port=8080', declares no form of kaiv. A .daiv file opens with '.!daiv', a \
         document as it is written with '.!kaiv' and a relational document with '.!raiv'. \
         Check the source: qua man SOURCE_NOT_OPENED"
    );
    let (out, err, ok) = qua(&d, &["::port", "bare.kaiv"], "");
    assert!(!ok && out.is_empty(), "{out}");
    assert_eq!(
        err,
        "error SOURCE_NOT_OPENED (mount): mount 'bare.kaiv': the first line, 'port=8080', \
         declares no form of kaiv. A .kaiv file opens with '.!kaiv', a canonical document with \
         '.!daiv' and a relational document with '.!raiv'. Check the source: qua man \
         SOURCE_NOT_OPENED"
    );
    let _ = std::fs::remove_dir_all(&d);
}
