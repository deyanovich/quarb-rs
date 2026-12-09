# quarb-text-markdown

The text adapter for Markdown of [Quarb](https://quarb.org), one
path language over everything tree-shaped. A Markdown file is read
as the document it was written to be: a heading opens a section
that holds its body, and under the sections stand paragraphs,
lists, quotations, code and notes. It is read straight from the
source, with no HTML in between.

```text
$ qua '//section | %(::lemma; :depth)' text:hymn.md
%(lemma = "The Hymn to Demeter"; depth = 1)
%(lemma = "The search"; depth = 2)

$ qua '/section/paragraph::' text:hymn.md
A hymn of the Homeric collection. It tells of the search.

$ qua '//paragraph->footnote::' text:hymn.md
Seventh or sixth century before our era.
```

The file is at <https://data.quarb.org/adapters/hymn.md>.

The prefix `text:` before a `.md` file asks for this reading. The
number of a heading's marks is its section's depth, and the
heading is the section's `::lemma`. Emphasis and links flatten to
their text, and an image is dropped. An item of a tight list is
its own text, and an item of a loose list holds paragraphs. A
fenced block is a `verbatim` block, with the word after the fence
as `:::lang`. A footnote's definition is a note outside the tree,
and its mark is an edge from the paragraph to the note. A pipe
table is a list of rows that carries the trait `<tabula>`. A YAML
header is the record `::head` of the document's node, with
`::title`, `::author` and `::tags` beside it.

## Where it is used

`qua`, the command-line tool, mounts a Markdown file under `text:`
through this crate: `cargo install qua`. So do the session `quai`,
the Python package and the build for the browser. In Rust the
entry is `quarb_text_markdown::parse`, which returns the
`TextModel` of `quarb-text`, on
[docs.rs](https://docs.rs/quarb-text-markdown).

More on [the text adapter for Markdown](https://quarb.org/adapters/text-markdown.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
