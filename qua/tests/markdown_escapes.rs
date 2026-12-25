//! The Markdown writer writes a block's text so that it reads back
//! as the text it was (spec, The node serializers: "html, markdown,
//! atrep and conllu render a node's subtree in the named notation,
//! each writing what the node's adapter models and nothing it does
//! not, so a round trip through an adapter that keeps less than its
//! source keeps that much").
//!
//! Until 0.77 `| markdown` wrote the text as it stood. A trait's
//! name in angle brackets (`<word>`) was an HTML tag to every reader
//! of Markdown, ours among them, and was dropped. A windowed push,
//! `.near@[-1..1](body)`, read back as a link the page never had. A
//! pair of stars was emphasis. Lang's export of the site of
//! 2026-12-04 found 588 such names on 111 pages and 41 accidental
//! links on 12. The HTML writer always escaped.
//!
//! Three more of the same round trip, found by writing every page of
//! the site and reading it back (lang, 2026-12-04): a heading's
//! references were not written (475 on 7 hub pages, by either
//! writer), a heading that ends in a brace group lost the group to
//! the reader's heading attributes, and a code block that prints a
//! fence closed its own.
//!
//! Since 0.78 the readings keep what a page sets as code and the
//! writers write it between backticks, where nothing is escaped
//! (the user's rulings of 2026-12-08, AS152 and AS155): the page's
//! `<code>` stretches, which were written as running text with a
//! backslash before each mark, are written as code.

use std::path::{Path, PathBuf};

/// A page whose text holds Markdown's own marks in every place the
/// writer writes running text: a heading, paragraphs, items, a
/// quote, a table's cells, a link's words. The code block holds the
/// same marks and is written as it stands.
const PAGE: &str = r#"<!doctype html><html><head><title>t</title></head><body>
<h1>The push {#x} and C# #</h1>
<p>The windowed push, <code>.near@[-1..1](body)</code>, feeds its body. A trait is <code>&lt;word&gt;</code>, a wildcard <code>/*</code> and <em>stress</em> is here, with <a href="/push.html">a [bracketed] link</a>.</p>
<p>Stars *a* and **b**, under _c_ and __d__, snake_case, 120_km, {*_km}, a tick `x`, a back\slash, ~~gone~~ and ~one~, an entity &amp;lt; and R&amp;D here.</p>
<p>A path ~/notes alone.</p>
<p># not a heading</p><p>- not an item</p><p>+ nor this</p><p>&gt; no quote</p>
<p>1. no list</p><p>12) nor this</p><p>---</p><p>2026. A year.</p>
<ul><li># item</li><li>- inner</li><li>3. three [x](y)</li></ul>
<blockquote><p>A quote with *stars*.</p></blockquote>
<table><tr><th>a|b</th><th>*c*</th></tr><tr><td>[d](e)</td><td>f_g</td></tr></table>
<pre><code>keep *this* [as](is) &lt;b&gt;</code></pre>
<h2><a href="/reference/push.html">Push</a> <code>.name(…)</code> and <a href="/x.html">more #1</a></h2>
<p>one</p>
<h2>Quantified push <code>.name(…){N}</code></h2>
<p>two</p>
<h2><a href="/z.html">Interpolated string <code>${word}</code></a></h2>
<pre><code class="language-markdown">A fenced block:

```rust
fn main() {}
```

and ```` four.</code></pre>
<p>after the code</p>
</body></html>
"#;

/// Two `code` elements with nothing between them, in a heading, a
/// paragraph and a table's cell; a span right after a link's end;
/// and a backtick of the prose beside a span.
const TOUCH: &str = "<html><body>\
<h3>Head <code>x</code><code>y</code></h3>\
<p>Binding <code>[::a = $$0::a]</code><code>[::b &gt; $$0::b]</code> holds, and \
<a href=\"https://example.org/l\"><code>in</code></a><code>out</code> after a link.</p>\
<p>A tick `<code>a</code> and <code>b</code>` beside code.</p>\
<table><tr><th>k</th><th>v</th></tr>\
<tr><td>one</td><td><code>p</code><code>q|r</code></td></tr></table>\
</body></html>\n";

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-mdesc-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("page.html"), PAGE).unwrap();
    dir
}

/// The command line of a run. A query that opens with an expression
/// head reads no source, and the tool tells of one named beside it
/// (SOURCE_UNREAD): such a query is run with none, the sources that
/// follow it on the line left out.
fn command_line<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let head = |a: &&str| {
        let a = a.trim_start();
        a.starts_with('=')
            || ((a.starts_with("def ") || a.starts_with("macro ")) && quarb::opens_with_head(a))
    };
    // (an environment is no source: `sh=shell:`, `u=exec:DIR`)
    let environment = |a: &str| a.contains("=shell:") || a.contains("=exec:");
    match args.iter().rposition(head) {
        Some(query) if args[query + 1..].iter().all(|a| !a.starts_with('-')) => {
            let mut line = args[..=query].to_vec();
            line.extend(args[query + 1..].iter().copied().filter(|a| environment(a)));
            line
        }
        _ => args.to_vec(),
    }
}

/// `qua` over a query and a target: standard output as printed,
/// with nothing on standard error.
fn qua(dir: &Path, query: &str, target: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(command_line(&[query, target]))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{query} {target}: {err}");
    assert_eq!(err, "", "{query} {target}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn the_written_markdown_reads_back_as_the_text() {
    let d = fixture("round");
    let written = qua(&d, "^ | markdown", "text:page.html");
    std::fs::write(d.join("back.md"), &written).unwrap();
    // the same nodes, the same text of each, the same links at
    // the same places, a heading's among them
    for query in [
        "//*",
        "//*::",
        "//paragraph::",
        "//section::lemma",
        "//verbatim::",
        "//ref | %(text = ::; target = ::target; at = :::at)",
    ] {
        assert_eq!(
            qua(&d, query, "text:back.md"),
            qua(&d, query, "text:page.html"),
            "{query}\n{written}"
        );
    }
    assert_eq!(
        qua(
            &d,
            "//ref | %(text = ::; target = ::target; at = :::at)",
            "text:back.md"
        )
        .lines()
        .collect::<Vec<_>>(),
        [
            r#"%(text = "a [bracketed] link"; target = "/push.html"; at = 114)"#,
            r#"%(text = "Push"; target = "/reference/push.html"; at = 0)"#,
            r#"%(text = "more #1"; target = "/x.html"; at = 18)"#,
            r#"%(text = "Interpolated string \${word}"; target = "/z.html"; at = 0)"#,
        ]
    );
    // and what is written, mark by mark
    for line in [
        r"# The push {\#x} and C\# \#",
        // a heading's links and its code; a closing brace inside
        // code is no heading attribute; code inside a link's words
        r"## [Push](/reference/push.html) `.name(…)` and [more \#1](/x.html)",
        "## Quantified push `.name(…){N}`",
        "## [Interpolated string `${word}`](/z.html)",
        // a fence longer than the fences the block prints
        "`````markdown",
        "`````",
        // code is written as it stands, between backticks
        r"The windowed push, `.near@[-1..1](body)`, feeds its body. A trait is `<word>`, a wildcard `/*` and stress is here, with [a \[bracketed\] link](/push.html).",
        r"Stars \*a\* and \*\*b\*\*, under \_c\_ and \_\_d\_\_, snake_case, 120_km, {\*\_km}, a tick \`x\`, a back\\slash, \~\~gone\~\~ and \~one\~, an entity \&lt; and R&D here.",
        "A path ~/notes alone.",
        r"\# not a heading",
        r"\- not an item",
        r"\+ nor this",
        r"\> no quote",
        r"1\. no list",
        r"12\) nor this",
        r"\---",
        r"2026\. A year.",
        r"- \# item",
        r"- \- inner",
        r"- 3\. three \[x\](y)",
        r"> A quote with \*stars\*.",
        r"| a\|b | \*c\* |",
        r"| \[d\](e) | f_g |",
        // a code block is no running text
        "keep *this* [as](is) <b>",
    ] {
        assert!(
            written.lines().any(|l| l == line),
            "no line {line:?} in\n{written}"
        );
    }
    // the HTML writer, which always escaped, reads back the same
    // way, with a heading's links, which it did not write either
    let html = qua(&d, "^ | html", "text:page.html");
    std::fs::write(d.join("back.html"), &html).unwrap();
    for query in [
        "//*::",
        "//ref | %(text = ::; target = ::target; at = :::at)",
    ] {
        assert_eq!(
            qua(&d, query, "text:back.html"),
            qua(&d, query, "text:page.html"),
            "{query}\n{html}"
        );
    }
    assert!(
        html.contains(
            "<h2><a href=\"/reference/push.html\">Push</a> <code>.name(…)</code> and <a \
             href=\"/x.html\">more #1</a></h2>"
        ),
        "{html}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A lone text handed to `| markdown` is written as it stands: it
/// is no node's subtree, and it may be Markdown already.
#[test]
fn a_lone_text_is_written_as_it_stands() {
    let d = fixture("lone");
    assert_eq!(
        qua(
            &d,
            r#"= "a *starred* [link](x) <b>" | markdown"#,
            "page.html"
        )
        .trim(),
        "a *starred* [link](x) <b>"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Two `code` elements with nothing between them. Written each
/// between its own backticks, `` `a``b` ``, they read back as one
/// span that holds two backticks, so the text read back was not the
/// text written (dev 4ca789bd, the first build to write code as
/// code; 0.77.0 wrote the words escaped and read them back whole).
/// The writer writes one code span over both: the same nodes, the
/// same text of each and the same links at the same places read
/// back, and the code as the spans Markdown can hold.
#[test]
fn touching_code_reads_back_as_the_text() {
    let d = fixture("touching");
    std::fs::write(d.join("touch.html"), TOUCH).unwrap();
    let written = qua(&d, "^ | markdown", "text:touch.html");
    assert!(
        written.contains("Binding `[::a = $$0::a][::b > $$0::b]` holds"),
        "{written}"
    );
    // (no two spans run together; the two backticks that do stand
    // side by side are the prose's escaped one and a span's own)
    assert!(!written.contains("]``["), "{written}");
    assert!(
        written.contains("A tick \\``a` and `b`\\` beside"),
        "{written}"
    );
    std::fs::write(d.join("touch.md"), &written).unwrap();
    for query in [
        "//*",
        "//*::",
        "//ref | %(text = ::; target = ::target; at = :::at)",
    ] {
        assert_eq!(
            qua(&d, query, "text:touch.md"),
            qua(&d, query, "text:touch.html"),
            "{query}\n{written}"
        );
    }
    assert_eq!(
        qua(&d, r"^\code | ::", "text:touch.md"),
        "xy\n[::a = $$0::a][::b > $$0::b]\nin\nout\na\nb\npq|r\n"
    );
    // the HTML writer keeps the two elements, and they read back
    // as the two spans
    let html = qua(&d, "^ | html", "text:touch.html");
    assert!(html.contains("<code>x</code><code>y</code>"), "{html}");
    std::fs::write(d.join("touch-back.html"), &html).unwrap();
    let codes = r"^\code | %(c = ::; s = :::start; e = :::end)";
    assert_eq!(
        qua(&d, codes, "text:touch-back.html"),
        qua(&d, codes, "text:touch.html")
    );
    let _ = std::fs::remove_dir_all(&d);
}
