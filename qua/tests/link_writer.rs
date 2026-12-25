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

/// Code that holds a link beside other words: in a heading, a
/// paragraph (one link, two links, a link with no space around
/// it), a list item and a table's cell.
const COVER_HTML: &str = "<html><body>\
<h2>Head <code>qua <a href=\"https://example.org/h\">man</a></code></h2>\
<p>Part: <code>qua <a href=\"https://example.org/p\">man</a> sort</code>, two: \
<code><a href=\"https://example.org/1\">a</a> <a href=\"https://example.org/2\">b</a></code>, \
glued: <code>foo<a href=\"https://example.org/g\">bar</a>baz</code>.</p>\
<ul><li>item <code><a href=\"https://example.org/li\">man</a> sort</code> here</li></ul>\
<table><tr><th>k</th><th>v</th></tr>\
<tr><td>one</td><td>see <code>qua <a href=\"https://example.org/c\">man</a> x|y</code></td></tr>\
</table></body></html>\n";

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

/// A `code` element that holds a link is written around the link by
/// the HTML writer, and the page written reads back as the page
/// read: the same code with the same ends, the same links at the
/// same places, the same nodes and the same text of each. A code
/// span of Markdown holds no link, so the Markdown writer writes
/// such a span in parts: the page it writes reads back with the same
/// nodes, the same text and the same links at the same places, and
/// its code in those parts. Either page, written again from what was
/// written, is the same page (the Readings, Serialization Commands:
/// "a `code` span as inline code … at its place in its block's
/// prose"; lang's finding of 2026-12-08).
#[test]
fn code_around_a_link_reads_back() {
    let d = fixture("cover");
    std::fs::write(d.join("cover.html"), COVER_HTML).unwrap();
    let codes = r"^\code | %(c = ::; s = :::start; e = :::end)";
    let refs = "//ref | %(t = ::; target = ::target; at = :::at)";

    let html = ok(&d, "^ | html", "text:cover.html");
    assert!(
        html.contains(r#"<code>qua <a href="https://example.org/p">man</a> sort</code>"#),
        "{html}"
    );
    std::fs::write(d.join("back.html"), &html).unwrap();
    for query in [codes, refs, "//*", "//*::"] {
        assert_eq!(
            ok(&d, query, "text:back.html"),
            ok(&d, query, "text:cover.html"),
            "{query}"
        );
    }
    assert_eq!(ok(&d, "^ | html", "text:back.html"), html);

    let markdown = ok(&d, "^ | markdown", "text:cover.html");
    assert!(
        markdown.contains("`qua` [`man`](https://example.org/p) `sort`"),
        "{markdown}"
    );
    std::fs::write(d.join("back.md"), &markdown).unwrap();
    for query in [refs, "//*", "//*::"] {
        assert_eq!(
            ok(&d, query, "text:back.md"),
            ok(&d, query, "text:cover.html"),
            "{query}"
        );
    }
    // the part span, in its three parts
    assert!(
        ok(&d, codes, "text:back.md").contains(
            "%(c = \"qua\"; s = 6; e = 9)\n%(c = \"man\"; s = 10; e = 13)\n%(c = \"sort\"; s = 14; e = 18)"
        ),
        "{}",
        ok(&d, codes, "text:back.md")
    );
    assert_eq!(ok(&d, "^ | markdown", "text:back.md"), markdown);
    let _ = std::fs::remove_dir_all(&d);
}

/// `qua` over a query and several mount strings: standard output as
/// printed.
fn ok_over(dir: &Path, query: &str, targets: &[&str]) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .arg(query)
        .args(targets)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{query} {targets:?}: {err}");
    assert_eq!(err, "", "{query} {targets:?}");
    String::from_utf8_lossy(&out.stdout).trim_end().to_string()
}

/// A table's cell is written with its links and its code whatever
/// stands between the writer and the reading (the Readings,
/// Serialization Commands: "The renderer is adapter-generic", "A
/// `ref` is written as a link wherever it stands, a table's cell
/// included"): the document alone, one of two mounts, a document of
/// a directory. (The reading named each cell's node to the writer by
/// its own number, in a value: under two mounts the mount table was
/// asked for a number that was another node's or none, and the cells
/// were written as their words, with no word said; under a
/// directory the number was past the directory's nodes and the
/// process ended. The review of 2026-12-17, text B1.)
#[test]
fn a_cell_keeps_its_links_under_any_mount() {
    let dir = std::env::temp_dir().join(format!("quarb-linkwriter-{}-cells", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("shelf")).unwrap();
    let notes = "# Notes\n\nA paragraph of the first document.\n";
    let poets = "# Poets\n\n| Poet | Work |\n|------|------|\n\
                 | Homer | the [Iliad](http://example.org/iliad) and `menin` |\n\
                 | Dante | the [Commedia](http://example.org/commedia) |\n";
    for at in ["", "shelf/"] {
        std::fs::write(dir.join(format!("{at}notes.md")), notes).unwrap();
        std::fs::write(dir.join(format!("{at}poets.md")), poets).unwrap();
    }
    let markdown = "| Poet | Work |\n|---|---|\n\
                    | Homer | the [Iliad](http://example.org/iliad) and `menin` |\n\
                    | Dante | the [Commedia](http://example.org/commedia) |";
    let html = "<tr><td>Homer</td><td>the <a href=\"http://example.org/iliad\">Iliad</a> and \
                <code>menin</code></td></tr>";
    for targets in [
        &["text:poets.md"][..],
        &["a=text:notes.md", "b=text:poets.md"],
        &["a=text:poets.md", "b=text:notes.md"],
        &["text:shelf"],
        &["a=text:shelf", "b=text:notes.md"],
    ] {
        assert_eq!(
            ok_over(&dir, "//*<tabula> | markdown", targets),
            markdown,
            "{targets:?}"
        );
        let written = ok_over(&dir, "//*<tabula> | html", targets);
        assert!(written.contains(html), "{targets:?}: {written}");
        // and `| #` reads the same grid everywhere
        assert_eq!(
            ok_over(&dir, "//*<tabula> | #", targets),
            "#(@(Poet; Work);\n  %(\"Homer\"; \"the Iliad and menin\");\n  %(\"Dante\"; \"the Commedia\"))",
            "{targets:?}"
        );
    }
}
