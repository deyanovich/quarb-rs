//! Inline code and links in the text readings and their writers
//! (the user's rulings of 2026-12-08, AS152, AS155 and AS157; the
//! Readings, draft 26: The Vocabulary, Serialization Commands).
//!
//! The reading keeps what the source sets as code, HTML's `code`
//! element and Markdown's backticks, as a span named `code` that
//! stands outside the tree and marks its stretch of its block's
//! prose; and it keeps a link wherever it stands, in a list item's
//! or a definition's bare text, in a table's cell and in a term,
//! where the HTML reading kept the links of paragraphs and headings
//! alone. A cell's reference answers its place under Markdown as
//! under HTML. `| markdown` and `| html` write both at their places,
//! a table's cell included. Until 0.78 no reading kept inline code,
//! and a list of links read as a list of words.
//!
//! Every value held here is what the tool printed when the work was
//! built, read against the Readings' sentences before it was kept.

use std::path::{Path, PathBuf};

const PAGE_HTML: &str = r#"<html><body>
<h1>Adapters <code>v1</code></h1>
<p>Run <code>qua --help</code> and read <a href="https://example.org/manual">the manual</a>.</p>
<ul>
<li><a href="https://example.org/csv">quarb-csv</a> .csv tables</li>
<li>plain item with <code>code</code> in it</li>
</ul>
<dl>
<dt><a href="https://example.org/t">term</a> one</dt>
<dd>defined by <a href="https://example.org/d">a link</a></dd>
</dl>
<table>
<thead><tr><th>name</th><th><a href="https://example.org/h">home</a></th></tr></thead>
<tbody>
<tr><td>csv</td><td>see <a href="https://example.org/c">the page</a> and <code>x | y</code></td></tr>
</tbody>
</table>
</body></html>
"#;

const PAGE_MD: &str = r#"# Adapters `v1`

Run `qua --help` and read [the manual](https://example.org/manual).

- [quarb-csv](https://example.org/csv) .csv tables
- plain item with `code` in it

| name | [home](https://example.org/h) |
|---|---|
| csv | see [the page](https://example.org/c) and `x \| y` |
"#;

const EDGE_HTML: &str = r#"<html><body>
<p>See <a href="https://example.org/q">run <code>qua</code> now</a> and <code>a`b</code> and <code><a href="https://example.org/in">inside</a></code>.</p>
<ul><li><em><a href="https://example.org/em">nested</a></em> word</li></ul>
<blockquote><h3>Quoted <code>head</code></h3><p>body</p></blockquote>
<pre><code class="language-sh">qua --help | less</code></pre>
<table>
<tr><th>k</th><th>v</th></tr>
<tr><td rowspan="2"><a href="https://example.org/s">span</a></td><td><code>one</code></td></tr>
<tr><td>two <a href="https://example.org/2">link</a></td></tr>
</table>
<p>Empty <code> </code> code.</p>
</body></html>
"#;

const COVER_HTML: &str = r#"<html><body>
<h2>Head <code>qua <a href="https://example.org/h">man</a></code></h2>
<p>Whole: <code><a href="https://example.org/w">sort</a></code>, part: <code>qua <a href="https://example.org/p">man</a> sort</code>.</p>
<p>Two: <code><a href="https://example.org/1">a</a> <a href="https://example.org/2">b</a></code>, glued: <code>foo<a href="https://example.org/g">bar</a>baz</code>.</p>
<ul><li>item <code><a href="https://example.org/li">man</a> sort</code> here</li></ul>
<table>
<tr><th>k</th><th>v</th></tr>
<tr><td>one</td><td>see <code>qua <a href="https://example.org/c">man</a> x|y</code></td></tr>
</table>
</body></html>
"#;

const TOUCH_HTML: &str = r#"<html><body>
<h3>Head <code>x</code><code>y</code></h3>
<p>Binding <code>[::a = $$0::a]</code><code>[::b &gt; $$0::b]</code> holds, and <a href="https://example.org/l"><code>in</code></a><code>out</code> after a link.</p>
<p>A tick `<code>a</code> and <code>b</code>` beside code.</p>
<table>
<tr><th>k</th><th>v</th></tr>
<tr><td>one</td><td><code>p</code><code>q|r</code></td></tr>
</table>
</body></html>
"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-inline-code-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("page.html"), PAGE_HTML).unwrap();
    std::fs::write(dir.join("page.md"), PAGE_MD).unwrap();
    std::fs::write(dir.join("edge.html"), EDGE_HTML).unwrap();
    std::fs::write(dir.join("cover.html"), COVER_HTML).unwrap();
    std::fs::write(dir.join("touch.html"), TOUCH_HTML).unwrap();
    dir
}

/// Standard output without its last line end, standard error
/// trimmed, and whether the run succeeded.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .env_remove("QUARB_TRACK")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

/// One run held to what it printed, what it said and how it ended.
fn held(dir: &Path, args: &[&str], out: &str, err: &str, good: bool) {
    assert_eq!(
        qua(dir, args),
        (out.to_string(), err.to_string(), good),
        "{args:?}"
    );
}

/// The code of a heading, a paragraph, a list item and a table's cell,
/// each with its two ends in its block's prose; the links of a
/// paragraph, a list item, a term, a definition and a cell, each with
/// its place, and a header cell's link, the table's own, with none.
/// The tree holds the references and no node for the code.
#[test]
fn the_html_reading_keeps_inline_code_and_links() {
    let d = fixture("the-html-reading-keeps-inline-code-and-links");
    held(
        &d,
        &[
            r#"^\code | %(c = ::; s = :::start; e = :::end)"#,
            "text:page.html",
        ],
        r#"%(c = "v1"; s = 9; e = 11)
%(c = "qua --help"; s = 4; e = 14)
%(c = "code"; s = 16; e = 20)
%(c = "x | y"; s = 23; e = 28)"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "//ref | %(t = ::; target = ::target; at = :::at; in = /..:name)",
            "text:page.html",
        ],
        r#"%(t = "the manual"; target = "https://example.org/manual"; at = 24; in = "paragraph")
%(t = "quarb-csv"; target = "https://example.org/csv"; at = 0; in = "unordered-item")
%(t = "term"; target = "https://example.org/t"; at = 0; in = "unordered-item")
%(t = "a link"; target = "https://example.org/d"; at = 21; in = "unordered-item")
%(t = "the page"; target = "https://example.org/c"; at = 10; in = "unordered-item")
%(t = "home"; target = "https://example.org/h"; at = null; in = "ordered-list")"#,
        "",
        true,
    );
    held(
        &d,
        &[r#"^\code->start | :name"#, "text:page.html"],
        r#"section
paragraph
unordered-item
unordered-item"#,
        "",
        true,
    );
    held(
        &d,
        &["^ | tree", "text:page.html"],
        r#"/
└── section
    ├── paragraph
    │   └── ref
    ├── unordered-list
    │   ├── unordered-item
    │   │   └── ref
    │   └── unordered-item
    ├── unordered-list
    │   └── unordered-item
    │       └── ref ×2
    └── ordered-list
        ├── ordered-item
        │   └── unordered-list
        │       ├── unordered-item
        │       └── unordered-item
        │           └── ref
        └── ref"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The same page in Markdown: the same spans, and a cell's reference
/// with its place in the cell's prose (it answered none).
#[test]
fn the_markdown_reading_keeps_inline_code_and_a_cells_place() {
    let d = fixture("the-markdown-reading-keeps-inline-code-and-a-cells-place");
    held(
        &d,
        &[
            r#"^\code | %(c = ::; s = :::start; e = :::end)"#,
            "text:page.md",
        ],
        r#"%(c = "v1"; s = 9; e = 11)
%(c = "qua --help"; s = 4; e = 14)
%(c = "code"; s = 16; e = 20)
%(c = "x | y"; s = 23; e = 28)"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "//ref | %(t = ::; target = ::target; at = :::at; in = /..:name)",
            "text:page.md",
        ],
        r#"%(t = "the manual"; target = "https://example.org/manual"; at = 24; in = "paragraph")
%(t = "quarb-csv"; target = "https://example.org/csv"; at = 0; in = "unordered-item")
%(t = "the page"; target = "https://example.org/c"; at = 10; in = "unordered-item")
%(t = "home"; target = "https://example.org/h"; at = null; in = "ordered-list")"#,
        "",
        true,
    );
    held(
        &d,
        &["^ | tree", "text:page.md"],
        r#"/
└── section
    ├── paragraph
    │   └── ref
    ├── unordered-list
    │   ├── unordered-item
    │   │   └── ref
    │   └── unordered-item
    └── ordered-list
        ├── ordered-item
        │   └── unordered-list
        │       ├── unordered-item
        │       └── unordered-item
        │           └── ref
        └── ref"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Backticks and a link in Markdown, a `code` and an `a` element in
/// HTML, in a heading, a paragraph, a list item, a term and a cell; a
/// vertical bar inside a cell's code is escaped as the cell's is. The
/// Markdown page written back is the page that was read.
#[test]
fn the_writers_write_both_at_their_places() {
    let d = fixture("the-writers-write-both-at-their-places");
    held(
        &d,
        &["^ | markdown", "text:page.html"],
        r#"# Adapters `v1`

Run `qua --help` and read [the manual](https://example.org/manual).

- [quarb-csv](https://example.org/csv) .csv tables
- plain item with `code` in it

- [term](https://example.org/t) one: defined by [a link](https://example.org/d)

| name | [home](https://example.org/h) |
|---|---|
| csv | see [the page](https://example.org/c) and `x \| y` |"#,
        "",
        true,
    );
    held(
        &d,
        &["^ | html", "text:page.html"],
        r#"<h1>Adapters <code>v1</code></h1>

<p>Run <code>qua --help</code> and read <a href="https://example.org/manual">the manual</a>.</p>

<ul>
<li><a href="https://example.org/csv">quarb-csv</a> .csv tables</li>
<li>plain item with <code>code</code> in it</li>
</ul>

<ul>
<li><a href="https://example.org/t">term</a> one: defined by <a href="https://example.org/d">a link</a></li>
</ul>

<table>
<thead>
<tr><th>name</th><th><a href="https://example.org/h">home</a></th></tr>
</thead>
<tbody>
<tr><td>csv</td><td>see <a href="https://example.org/c">the page</a> and <code>x | y</code></td></tr>
</tbody>
</table>"#,
        "",
        true,
    );
    held(
        &d,
        &["^ | markdown", "text:page.md"],
        r#"# Adapters `v1`

Run `qua --help` and read [the manual](https://example.org/manual).

- [quarb-csv](https://example.org/csv) .csv tables
- plain item with `code` in it

| name | [home](https://example.org/h) |
|---|---|
| csv | see [the page](https://example.org/c) and `x \| y` |"#,
        "",
        true,
    );
    held(
        &d,
        &["^ | html", "text:page.md"],
        r#"<h1>Adapters <code>v1</code></h1>

<p>Run <code>qua --help</code> and read <a href="https://example.org/manual">the manual</a>.</p>

<ul>
<li><a href="https://example.org/csv">quarb-csv</a> .csv tables</li>
<li>plain item with <code>code</code> in it</li>
</ul>

<table>
<thead>
<tr><th>name</th><th><a href="https://example.org/h">home</a></th></tr>
</thead>
<tbody>
<tr><td>csv</td><td>see <a href="https://example.org/c">the page</a> and <code>x | y</code></td></tr>
</tbody>
</table>"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Code inside a link's words is written inside the link; code that
/// holds a backtick takes two; a link inside a `code` element is both,
/// the link around the code; a link under inline markup in a list item
/// is kept; a heading inside a quotation is a paragraph and keeps its
/// code; a verbatim block is no span; a spanning cell's link is written
/// wherever its text stands; code that is white space alone marks
/// nothing.
#[test]
fn the_edges_of_code_and_links() {
    let d = fixture("the-edges-of-code-and-links");
    held(
        &d,
        &[
            r#"^\code | %(c = ::; s = :::start; e = :::end)"#,
            "text:edge.html",
        ],
        r#"%(c = "qua"; s = 8; e = 11)
%(c = "a`b"; s = 20; e = 23)
%(c = "inside"; s = 28; e = 34)
%(c = "head"; s = 7; e = 11)
%(c = "one"; s = 3; e = 6)"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "//ref | %(t = ::; target = ::target; at = :::at; in = /..:name)",
            "text:edge.html",
        ],
        r#"%(t = "run qua now"; target = "https://example.org/q"; at = 4; in = "paragraph")
%(t = "inside"; target = "https://example.org/in"; at = 28; in = "paragraph")
%(t = "nested"; target = "https://example.org/em"; at = 0; in = "unordered-item")
%(t = "span"; target = "https://example.org/s"; at = 3; in = "unordered-item")
%(t = "link"; target = "https://example.org/2"; at = 7; in = "unordered-item")"#,
        "",
        true,
    );
    held(
        &d,
        &["^ | markdown", "text:edge.html"],
        r#"See [run `qua` now](https://example.org/q) and ``a`b`` and [`inside`](https://example.org/in).

- [nested](https://example.org/em) word

> Quoted `head`
>
> body

```sh
qua --help | less
```

| k | v |
|---|---|
| [span](https://example.org/s) | `one` |
| [span](https://example.org/s) | two [link](https://example.org/2) |

Empty code."#,
        "",
        true,
    );
    held(
        &d,
        &["^ | html", "text:edge.html"],
        r#"<p>See <a href="https://example.org/q">run <code>qua</code> now</a> and <code>a`b</code> and <a href="https://example.org/in"><code>inside</code></a>.</p>

<ul>
<li><a href="https://example.org/em">nested</a> word</li>
</ul>

<blockquote>
<p>Quoted <code>head</code></p>
<p>body</p>
</blockquote>

<pre><code class="language-sh">qua --help | less</code></pre>

<table>
<thead>
<tr><th>k</th><th>v</th></tr>
</thead>
<tbody>
<tr><td><a href="https://example.org/s">span</a></td><td><code>one</code></td></tr>
<tr><td><a href="https://example.org/s">span</a></td><td>two <a href="https://example.org/2">link</a></td></tr>
</tbody>
</table>

<p>Empty code.</p>"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A `code` element that holds a link beside other words: the reading
/// keeps the span whole and the link inside it. The HTML writer writes
/// the element around the link. Markdown has no code around a link, so
/// its writer writes the span in parts, the link's words as code inside
/// the link and the white space at a cut outside the marks. A span of
/// its link's own extent is written inside the link by both (lang's
/// finding of 2026-12-08: such a span was written as its words).
#[test]
fn code_that_holds_a_link_is_written_around_it() {
    let d = fixture("code-that-holds-a-link-is-written-around-it");
    held(
        &d,
        &[
            r#"^\code | %(c = ::; s = :::start; e = :::end)"#,
            "text:cover.html",
        ],
        r#"%(c = "qua man"; s = 5; e = 12)
%(c = "sort"; s = 7; e = 11)
%(c = "qua man sort"; s = 19; e = 31)
%(c = "a b"; s = 5; e = 8)
%(c = "foobarbaz"; s = 17; e = 26)
%(c = "man sort"; s = 5; e = 13)
%(c = "qua man x|y"; s = 7; e = 18)"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "//ref | %(t = ::; target = ::target; at = :::at; in = /..:name)",
            "text:cover.html",
        ],
        r#"%(t = "man"; target = "https://example.org/h"; at = 9; in = "section")
%(t = "sort"; target = "https://example.org/w"; at = 7; in = "paragraph")
%(t = "man"; target = "https://example.org/p"; at = 23; in = "paragraph")
%(t = "a"; target = "https://example.org/1"; at = 5; in = "paragraph")
%(t = "b"; target = "https://example.org/2"; at = 7; in = "paragraph")
%(t = "bar"; target = "https://example.org/g"; at = 20; in = "paragraph")
%(t = "man"; target = "https://example.org/li"; at = 5; in = "unordered-item")
%(t = "man"; target = "https://example.org/c"; at = 11; in = "unordered-item")"#,
        "",
        true,
    );
    held(
        &d,
        &["^ | markdown", "text:cover.html"],
        r#"## Head `qua` [`man`](https://example.org/h)

Whole: [`sort`](https://example.org/w), part: `qua` [`man`](https://example.org/p) `sort`.

Two: [`a`](https://example.org/1) [`b`](https://example.org/2), glued: `foo`[`bar`](https://example.org/g)`baz`.

- item [`man`](https://example.org/li) `sort` here

| k | v |
|---|---|
| one | see `qua` [`man`](https://example.org/c) `x\|y` |"#,
        "",
        true,
    );
    held(
        &d,
        &["^ | html", "text:cover.html"],
        r#"<h2>Head <code>qua <a href="https://example.org/h">man</a></code></h2>

<p>Whole: <a href="https://example.org/w"><code>sort</code></a>, part: <code>qua <a href="https://example.org/p">man</a> sort</code>.</p>

<p>Two: <code><a href="https://example.org/1">a</a> <a href="https://example.org/2">b</a></code>, glued: <code>foo<a href="https://example.org/g">bar</a>baz</code>.</p>

<ul>
<li>item <code><a href="https://example.org/li">man</a> sort</code> here</li>
</ul>

<table>
<thead>
<tr><th>k</th><th>v</th></tr>
</thead>
<tbody>
<tr><td>one</td><td>see <code>qua <a href="https://example.org/c">man</a> x|y</code></td></tr>
</tbody>
</table>"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Two `code` elements with nothing between them are two spans to the
/// reading, and the HTML writer writes the two elements. Two code spans
/// of Markdown cannot touch: written each between its own backticks,
/// they read back as one span that holds two backticks. So the Markdown
/// writer writes one code span over both, in a heading, a paragraph and
/// a table's cell. A span after a link's end keeps its own marks, and a
/// backtick of the prose beside a span is escaped and stays the prose's.
#[test]
fn code_that_touches_code_is_one_span_in_markdown() {
    let d = fixture("code-that-touches-code-is-one-span-in-markdown");
    held(
        &d,
        &[
            r#"^\code | %(c = ::; s = :::start; e = :::end)"#,
            "text:touch.html",
        ],
        r#"%(c = "x"; s = 5; e = 6)
%(c = "y"; s = 6; e = 7)
%(c = "[::a = $$0::a]"; s = 8; e = 22)
%(c = "[::b > $$0::b]"; s = 22; e = 36)
%(c = "in"; s = 48; e = 50)
%(c = "out"; s = 50; e = 53)
%(c = "a"; s = 8; e = 9)
%(c = "b"; s = 14; e = 15)
%(c = "p"; s = 3; e = 4)
%(c = "q|r"; s = 4; e = 7)"#,
        "",
        true,
    );
    held(
        &d,
        &["^ | markdown", "text:touch.html"],
        r#"### Head `xy`

Binding `[::a = $$0::a][::b > $$0::b]` holds, and [`in`](https://example.org/l)`out` after a link.

A tick \``a` and `b`\` beside code.

| k | v |
|---|---|
| one | `pq\|r` |"#,
        "",
        true,
    );
    held(
        &d,
        &["^ | html", "text:touch.html"],
        r#"<h3>Head <code>x</code><code>y</code></h3>

<p>Binding <code>[::a = $$0::a]</code><code>[::b &gt; $$0::b]</code> holds, and <a href="https://example.org/l"><code>in</code></a><code>out</code> after a link.</p>

<p>A tick `<code>a</code> and <code>b</code>` beside code.</p>

<table>
<thead>
<tr><th>k</th><th>v</th></tr>
</thead>
<tbody>
<tr><td>one</td><td><code>p</code><code>q|r</code></td></tr>
</tbody>
</table>"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}
