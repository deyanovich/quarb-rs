//! A deep walk for a trait enters a page's document at the web
//! level. The web adapter's cost hint took a bare trait for a sign
//! that the walk seeks the level's own rows, and stopped it at every
//! page: `//<row>` over a site counted 0 while a child step from a
//! table found its rows, and no warning said so (found by lang on
//! 0.76.0, 2026-12-03). The words are not the web level's alone: a
//! table's rows wear `row`. The hint prunes by a row's name still,
//! and the answers of those walks are as they were.

use std::path::{Path, PathBuf};

fn site(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-webwalk-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("site")).unwrap();
    std::fs::write(
        dir.join("site/index.html"),
        "<!DOCTYPE html><html><head><title>T</title></head><body><h1>T</h1>\
         <p>One paragraph.</p>\
         <table><tr><th>work</th><th>year</th></tr>\
         <tr><td>Faust</td><td>1808</td></tr>\
         <tr><td>Candide</td><td>1759</td></tr></table>\
         <ul><li>an item</li></ul></body></html>\n",
    )
    .unwrap();
    dir
}

fn ok(dir: &Path, query: &str, target: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args([query, target])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{query} {target}: {err}");
    assert_eq!(err, "", "{query} {target}");
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .replace('\n', " ")
}

#[test]
fn a_walk_for_a_trait_enters_a_pages_document() {
    let d = site("rows");
    // what the page's own reading answers
    assert_eq!(ok(&d, "//<row> @| count", "text:site/index.html"), "2");
    // the same rows from the site, by every road to them
    for query in [
        "//<row> @| count",
        "//*<row> @| count",
        "//ordered-item<row> @| count",
        "//page//<row> @| count",
        "//<tabula>/<row> @| count",
    ] {
        assert_eq!(ok(&d, query, "web:site"), "2", "{query}");
    }
    assert_eq!(ok(&d, "//<cell> @| count", "web:site"), "4");
    assert_eq!(
        ok(&d, "//<row> | :traits", "web:site"),
        r#"@("ordered-item"; "block"; "row") @("ordered-item"; "block"; "row")"#
    );
    // the web level's own rows, as before
    assert_eq!(ok(&d, "//page @| count", "web:site"), "1");
    assert_eq!(ok(&d, "//<page> @| count", "web:site"), "1");
    assert_eq!(ok(&d, "//<site> @| count", "web:site"), "1");
    let _ = std::fs::remove_dir_all(&d);
}

/// A page's row renders its document. `markdown` and `html` took a
/// node outside the block vocabulary for one paragraph of its
/// prose, so `//page | markdown` wrote a page's headings, lists and
/// code as plain lines, where `//page/* | markdown` wrote their
/// marks (found by lang on 0.76.0, 2026-12-03). A node that holds
/// blocks renders them, as the document's root does.
#[test]
fn a_pages_row_renders_its_document() {
    let d = site("render");
    std::fs::write(
        d.join("site/index.html"),
        "<!DOCTYPE html><html><head><title>M</title></head><body><h1>The title</h1>\
         <p>A paragraph.</p><h2>Second</h2><ul><li>an item</li></ul>\
         <ol><li>first</li></ol>\
         <pre><code class=\"language-rust\">fn main() {}</code></pre></body></html>\n",
    )
    .unwrap();
    let markdown =
        "# The title  A paragraph.  ## Second  - an item  1. first  ```rust fn main() {} ```";
    assert_eq!(ok(&d, "//page | markdown", "web:site"), markdown);
    assert_eq!(ok(&d, "//page/* | markdown", "web:site"), markdown);
    assert_eq!(ok(&d, "^ | markdown", "text:site/index.html"), markdown);
    assert_eq!(
        ok(&d, "//page | html", "web:site"),
        "<h1>The title</h1>  <p>A paragraph.</p>  <h2>Second</h2>  <ul> <li>an item</li> </ul>  \
         <ol> <li>first</li> </ol>  <pre><code class=\"language-rust\">fn main() {}</code></pre>"
    );
    // the page's text is as it was
    assert_eq!(
        ok(&d, "//page | ::", "web:site"),
        "The title A paragraph. Second an item first fn main() {}"
    );
    let _ = std::fs::remove_dir_all(&d);
}
