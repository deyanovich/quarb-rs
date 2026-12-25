//! A line break of an HTML page is a space in every block's text. It
//! was a space in a cell, a list item and a bare run, and nothing in
//! a paragraph, a heading, a term and a caption, where two words
//! then read as one: `<p>Arma<br>virumque cano.</p>` was
//! `Armavirumque cano.`, and a token fewer under `corpus:` (the
//! review of 2026-12-17, text W6).

use std::path::{Path, PathBuf};

const PAGE: &str = "<html><body>\
<h1>Arma<br>virumque</h1>\
<p>Troiae<br>qui primus ab oris</p>\
<ul><li>Italiam<br>fato</li></ul>\
<dl><dt>Lavinia<br>que</dt><dd>venit<br>litora</dd></dl>\
<table><caption>multum<br>ille</caption><tr><th>et<br>terris</th></tr><tr><td>iactatus<br>et alto</td></tr></table>\
</body></html>";

fn fixture() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-html-br-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("aeneid.html"), PAGE).unwrap();
    dir
}

/// Standard output and standard error, each without its last line
/// end.
fn qua(dir: &Path, query: &str, source: &str) -> (String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .args([query, source])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim_end().to_string(),
        String::from_utf8_lossy(&out.stderr).trim_end().to_string(),
    )
}

#[test]
fn a_line_break_parts_two_words_in_every_block() {
    let d = fixture();
    // every node's record: no two words joined anywhere
    let whole = qua(&d, "//* | %", "text:aeneid.html").0;
    for joined in ["Armavirumque", "Troiaequi", "Laviniaque", "multumille"] {
        assert!(!whole.contains(joined), "{joined}: {whole}");
    }
    assert_eq!(
        qua(&d, "//paragraph::", "text:aeneid.html"),
        ("Troiae qui primus ab oris".to_string(), String::new())
    );
    assert_eq!(
        qua(&d, "//section::title", "text:aeneid.html"),
        ("Arma virumque".to_string(), String::new())
    );
    let _ = std::fs::remove_dir_all(&d);
}
