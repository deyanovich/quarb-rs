//! "Any block element's id names its block" (Readings, the web
//! reading). A heading, a paragraph, a quotation and a `pre` bore the
//! name; a list, an item, a definition list, a table and a quotation
//! wrapped in a figure bore none, so a link to one of them was an
//! undefined reference, and so was a link to a `div` or a `section`,
//! which is no block of the vocabulary and is a point where it opens
//! (lang's finding of 2026-12-18, fix F48).

use std::path::{Path, PathBuf};

const PAGE: &str = r##"<html><body>
<h1 id="top">Works</h1>
<p id="p">An epic and its sequel.</p>
<ul id="ul"><li id="li">Iliad</li><li>Odyssey</li></ul>
<ol id="ol"><li id="first">Aeneid</li></ol>
<dl id="dl"><dt>Homer</dt><dd>The poet of the Iliad.</dd></dl>
<table id="tb"><tr><th>title</th><th>books</th></tr><tr><td>Iliad</td><td>24</td></tr></table>
<figure id="fig"><blockquote>Sing, goddess.</blockquote><figcaption>Homer</figcaption></figure>
<div id="div"><p>In a division.</p></div>
<section id="sec"><p>In a section.</p></section>
<p>See <a href="#top">top</a>, <a href="#p">p</a>, <a href="#ul">ul</a>, <a href="#li">li</a>,
<a href="#ol">ol</a>, <a href="#first">first</a>, <a href="#dl">dl</a>, <a href="#tb">tb</a>,
<a href="#fig">fig</a>, <a href="#div">div</a>, <a href="#sec">sec</a> and
<a href="#nowhere">nowhere</a>.</p>
</body></html>
"##;

fn fixture() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-block-ids-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("works.html"), PAGE).unwrap();
    dir
}

/// Standard output and standard error, each without its last line
/// end.
fn qua(dir: &Path, query: &str) -> (String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .args([query, "text:works.html"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim_end().to_string(),
        String::from_utf8_lossy(&out.stderr).trim_end().to_string(),
    )
}

#[test]
fn a_link_to_a_block_by_its_id_lands() {
    let d = fixture();
    // the one link that names nothing is the one undefined reference
    assert_eq!(
        qua(&d, "//*<undef-ref> | ::target"),
        ("#nowhere".to_string(), String::new())
    );
    let _ = std::fs::remove_dir_all(&d);
}
