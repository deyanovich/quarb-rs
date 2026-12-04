//! `| markdown` and `| html` write a reference with its target, at
//! its place (the user's ruling of 2026-12-03, AS41 and AS30 A,
//! relayed by lang). A `ref` of the text reading answers `:::at`,
//! the number of characters of its block's prose that stand before
//! its text, where the format's reader records the place (HTML and
//! Markdown do), and the writers put the link there. Until 0.76.0 a
//! link was written as its words alone, and under a list item or a
//! blockquote it was written a second time as a paragraph after the
//! block.

use std::path::{Path, PathBuf};

const PAGE_MD: &str = "# Links\n\n\
Three canticles there are, and in [three canticles](https://example.org/commedia) it stays. \
See [the frame](#the-frame).\n\n\
- See [the frame](#the-frame)\n\
- [Inferno](inferno.md) first, then [Paradiso](<il paradiso.md>).\n\n\
> Quoted with [a link](https://example.org/q).\n\n\
## The frame\n\nLast words.\n";

const PAGE_HTML: &str = "<html><body><h1>Links</h1>\
<p>Three canticles there are, and in <a href=\"https://example.org/commedia?a=1&amp;b=2\">three \
canticles</a> it stays. See <a href=\"#the-frame\"> the frame</a>.</p>\
<h2 id=\"the-frame\">The frame</h2><p>Last words.</p></body></html>\n";

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-linkwriter-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("page.md"), PAGE_MD).unwrap();
    std::fs::write(dir.join("page.html"), PAGE_HTML).unwrap();
    dir
}

/// `qua` over a query and a target: standard output as printed.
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
    String::from_utf8_lossy(&out.stdout).trim_end().to_string()
}

/// A ref answers its place: the characters of its block's prose
/// before its text, the same count `substr` takes.
#[test]
fn a_ref_answers_its_place() {
    let d = fixture("at");
    assert_eq!(
        ok(&d, "//ref | %(t = ::; at = :::at)", "text:page.md"),
        "%(t = \"three canticles\"; at = 34)\n\
         %(t = \"the frame\"; at = 64)\n\
         %(t = \"the frame\"; at = 4)\n\
         %(t = \"Inferno\"; at = 0)\n\
         %(t = \"Paradiso\"; at = 20)\n\
         %(t = \"a link\"; at = 12)"
    );
    // the block's prose from there is the ref's text
    assert_eq!(
        ok(
            &d,
            "//paragraph[1] | .p(::) | /ref | .t(::) | $.p | substr((:::at + 1)..(:::at + ($.t | cc)))",
            "text:page.md"
        ),
        "three canticles\nthe frame"
    );
    // HTML: the white space folded, and a link that opens with a
    // space starts after it
    assert_eq!(
        ok(&d, "//ref | %(t = ::; at = :::at)", "text:page.html"),
        "%(t = \"three canticles\"; at = 34)\n%(t = \"the frame\"; at = 64)"
    );
    assert_eq!(ok(&d, "//ref[1] | :meta", "text:page.md"), "@(:::at)");
    let _ = std::fs::remove_dir_all(&d);
}

/// Markdown: `[text](target)` at the place, so the second "three
/// canticles" is the link and the first stays plain. A target with
/// a space stands in angle brackets. A list item's and a
/// blockquote's links are written in their text and nowhere else.
#[test]
fn markdown_writes_the_link_at_its_place() {
    let d = fixture("md");
    assert_eq!(
        ok(&d, "^ | markdown", "text:page.md"),
        "# Links\n\n\
         Three canticles there are, and in [three canticles](https://example.org/commedia) it \
         stays. See [the frame](#the-frame).\n\n\
         - See [the frame](#the-frame)\n\
         - [Inferno](inferno.md) first, then [Paradiso](<il paradiso.md>).\n\n\
         > Quoted with [a link](https://example.org/q).\n\n\
         ## The frame\n\nLast words."
    );
    // what is written reads back as the same references
    std::fs::write(
        d.join("again.md"),
        ok(&d, "^ | markdown", "text:page.md") + "\n",
    )
    .unwrap();
    let refs = "//ref | %(t = ::; ::target; at = :::at)";
    assert_eq!(ok(&d, refs, "text:again.md"), ok(&d, refs, "text:page.md"));
    assert_eq!(
        ok(&d, "^ | ::", "text:again.md"),
        ok(&d, "^ | ::", "text:page.md")
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// HTML: an `a` element with the target escaped, in the same hand.
/// From an HTML source the Markdown is the same links.
#[test]
fn html_writes_an_anchor_at_its_place() {
    let d = fixture("html");
    assert_eq!(
        ok(&d, "//paragraph[1] | html", "text:page.html"),
        "<p>Three canticles there are, and in <a \
         href=\"https://example.org/commedia?a=1&amp;b=2\">three canticles</a> it stays. See <a \
         href=\"#the-frame\">the frame</a>.</p>"
    );
    assert_eq!(
        ok(&d, "//paragraph[1] | markdown", "text:page.html"),
        "Three canticles there are, and in [three \
         canticles](https://example.org/commedia?a=1&b=2) it stays. See [the frame](#the-frame)."
    );
    assert_eq!(
        ok(&d, "/*/unordered-list | html", "text:page.md"),
        "<ul>\n<li>See <a href=\"#the-frame\">the frame</a></li>\n\
         <li><a href=\"inferno.md\">Inferno</a> first, then <a href=\"il \
         paradiso.md\">Paradiso</a>.</li>\n</ul>"
    );
    let _ = std::fs::remove_dir_all(&d);
}
