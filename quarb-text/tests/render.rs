//! Rendering the text vocabulary back to markup.

use quarb::ArborAdapter;
use quarb_text::{Block, Container, Render, TextModel, render_node};

fn doc() -> TextModel {
    TextModel::build(vec![
        Block::Heading {
            level: 1,
            lemma: "Guide".into(),
        },
        Block::Paragraph {
            text: "Intro <text>.".into(),
        },
        Block::Heading {
            level: 2,
            lemma: "Usage".into(),
        },
        Block::Open {
            kind: Container::Blockquote,
            lemma: None,
        },
        Block::Paragraph {
            text: "Quoted wisdom.".into(),
        },
        Block::Close {
            hypograph: Some("Sage".into()),
        },
        Block::Open {
            kind: Container::UnorderedList,
            lemma: None,
        },
        Block::Open {
            kind: Container::Item,
            lemma: None,
        },
        Block::Text {
            text: "alpha".into(),
        },
        Block::Close { hypograph: None },
        Block::Open {
            kind: Container::Item,
            lemma: None,
        },
        Block::Text {
            text: "beta".into(),
        },
        Block::Open {
            kind: Container::UnorderedList,
            lemma: None,
        },
        Block::Open {
            kind: Container::Item,
            lemma: None,
        },
        Block::Text {
            text: "beta-child".into(),
        },
        Block::Close { hypograph: None },
        Block::Close { hypograph: None },
        Block::Close { hypograph: None },
        Block::Close { hypograph: None },
        Block::Verbatim {
            lang: Some("rust".into()),
            text: "fn main() {}".into(),
        },
    ])
}

#[test]
fn markdown_render() {
    let m = doc();
    assert_eq!(
        render_node(&m, m.root(), Render::Markdown),
        "\
# Guide

Intro \\<text>.

## Usage

> Quoted wisdom.
>
> — Sage

- alpha
- beta
  - beta-child

```rust
fn main() {}
```"
    );
}

#[test]
fn html_render() {
    let m = doc();
    assert_eq!(
        render_node(&m, m.root(), Render::Html),
        "\
<h1>Guide</h1>

<p>Intro &lt;text&gt;.</p>

<h2>Usage</h2>

<blockquote>
<p>Quoted wisdom.</p>
<footer>Sage</footer>
</blockquote>

<ul>
<li>alpha</li>
<li>beta
<ul>
<li>beta-child</li>
</ul></li>
</ul>

<pre><code class=\"language-rust\">fn main() {}</code></pre>"
    );
}

#[test]
fn plain_render() {
    let m = doc();
    assert_eq!(
        render_node(&m, m.root(), Render::Plain),
        "\
Guide

Intro <text>.

Usage

Quoted wisdom.
— Sage

- alpha
- beta
  - beta-child

fn main() {}"
    );
}

/// Rendering a single result subtree — a section — not the root.
#[test]
fn subtree_render() {
    let m = doc();
    let usage = *quarb::run("//section[::lemma = 'Usage']", &m)
        .ok()
        .and_then(|r| match r {
            quarb::QueryResult::Nodes(ns) => Some(ns),
            _ => None,
        })
        .unwrap()
        .first()
        .unwrap();
    let md = render_node(&m, usage, Render::Markdown);
    assert!(md.starts_with("## Usage\n"));
    assert!(md.contains("> Quoted wisdom."));
}

/// A table the reading lowered to a list is written as a table
/// where the markup has one (the user's ruling of 2026-12-03): a
/// pipe table in Markdown, a `<table>` in HTML. Plain text has no
/// table and keeps the list. Until 0.76.0 Markdown and HTML wrote
/// the list too, a numbered item per row.
#[test]
fn a_table_renders_as_a_table() {
    let m = TextModel::build(vec![Block::Table {
        lemma: None,
        headers: Some(vec!["Name".into(), "Role".into()]),
        rows: vec![vec!["Alice".into(), "captain".into()]],
    }]);
    assert_eq!(
        render_node(&m, m.root(), Render::Markdown),
        "| Name | Role |\n|---|---|\n| Alice | captain |"
    );
    assert_eq!(
        render_node(&m, m.root(), Render::Html),
        "<table>\n<thead>\n<tr><th>Name</th><th>Role</th></tr>\n</thead>\n\
         <tbody>\n<tr><td>Alice</td><td>captain</td></tr>\n</tbody>\n</table>"
    );
    assert_eq!(
        render_node(&m, m.root(), Render::Plain),
        "1. - Name: Alice\n   - Role: captain"
    );
}

/// The caption, a cell left empty (the reading keeps no node for
/// it, and the writer leaves its column empty as `| #` reads a
/// hole there), a `|` in a cell, and a mark of Markdown's own in
/// one (`<c>`), which the Markdown writer puts behind a backslash.
#[test]
fn a_table_keeps_its_caption_its_holes_and_its_pipes() {
    let m = TextModel::build(vec![Block::Table {
        lemma: Some("Crew".into()),
        headers: Some(vec!["Name".into(), "Role".into(), "Note".into()]),
        rows: vec![
            vec!["Ahab".into(), "captain".into(), "".into()],
            vec!["Ishmael".into(), "".into(), "a|b <c>".into()],
        ],
    }]);
    assert_eq!(
        render_node(&m, m.root(), Render::Markdown),
        "Crew\n\n| Name | Role | Note |\n|---|---|---|\n\
         | Ahab | captain |  |\n| Ishmael |  | a\\|b \\<c> |"
    );
    assert_eq!(
        render_node(&m, m.root(), Render::Html),
        "<table>\n<caption>Crew</caption>\n<thead>\n\
         <tr><th>Name</th><th>Role</th><th>Note</th></tr>\n</thead>\n<tbody>\n\
         <tr><td>Ahab</td><td>captain</td><td></td></tr>\n\
         <tr><td>Ishmael</td><td></td><td>a|b &lt;c&gt;</td></tr>\n</tbody>\n</table>"
    );
}

/// A table without headers is written by position: Markdown gives
/// it the empty header row a pipe table cannot do without, HTML no
/// `<thead>`.
#[test]
fn a_table_without_headers_is_written_by_position() {
    let m = TextModel::build(vec![Block::Table {
        lemma: None,
        headers: None,
        rows: vec![vec!["a".into(), "b".into()], vec!["c".into(), "d".into()]],
    }]);
    assert_eq!(
        render_node(&m, m.root(), Render::Markdown),
        "|  |  |\n|---|---|\n| a | b |\n| c | d |"
    );
    assert_eq!(
        render_node(&m, m.root(), Render::Html),
        "<table>\n<tbody>\n<tr><td>a</td><td>b</td></tr>\n\
         <tr><td>c</td><td>d</td></tr>\n</tbody>\n</table>"
    );
}
