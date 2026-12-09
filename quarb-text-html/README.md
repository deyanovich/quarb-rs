# quarb-text-html

The text adapter for HTML of [Quarb](https://quarb.org), one path
language over everything tree-shaped. A page is read as the
document a reader sees: a heading opens a section that holds its
body, and under the sections stand paragraphs, lists, quotations,
verbatim blocks and tables. The markup around the text is gone.

```text
$ qua '//* @| count' hymn.html
31

$ qua '//* @| count' text:hymn.html
14

$ qua '//section | %(::lemma; :depth)' text:hymn.html
%(lemma = "The Hymn to Demeter"; depth = 1)
%(lemma = "The search"; depth = 2)
```

The file is at <https://data.quarb.org/adapters/hymn.html>.

The prefix `text:` before an `.html` file asks for this reading.
Nothing is read from scripts, styles, navigation, the page's
header and footer, side panels, forms or media, and a wrapper such
as `div` leaves no node. A heading is its section's `::lemma`. A
`cite` or a `footer` that closes a `blockquote` is its
`::hypograph`. A `pre` is a `verbatim` block, and a table is a
list of rows that carries the trait `<tabula>`. Inline markup
flattens to its text. What the head declares is the record
`::head` of the document's node, with the title as `::title`
beside it.

## Where it is used

`qua`, the command-line tool, mounts an HTML file under `text:`
through this crate: `cargo install qua`. So do the session `quai`,
the Python package and the build for the browser. The EPUB reader
`quarb-text-epub` and the web adapter `quarb-web` read their pages
through it. In Rust the entry is `quarb_text_html::parse`, which
returns the `TextModel` of `quarb-text`, on
[docs.rs](https://docs.rs/quarb-text-html).

More on [the text adapter for HTML](https://quarb.org/adapters/text-html.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
