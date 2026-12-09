# quarb-text

The text model of [Quarb](https://quarb.org), one path language
over everything tree-shaped. A document is read as its reader sees
it: sections, paragraphs, quotations, lists, tables and notes.

It is the shared core of the text level. A format crate turns its
file into a flat run of blocks, and this crate derives the section
tree from the headings and answers the queries. A query written
over one format reads another unchanged:

```text
$ qua '//section::lemma' text:whitewash.md
The Glorious Whitewasher
The fence
The law
The takings

$ qua '//section::lemma' text:whitewash.html
The Glorious Whitewasher
The fence
The law
The takings
```

The files are at <https://data.quarb.org/guides/whitewash.md> and
<https://data.quarb.org/guides/whitewash.html>.

A section holds its body, and its heading is its `::lemma`. The
bare `::` of a node is what it says, markup gone. A note stands
outside the tree, and the edge `->footnote` leads to it from the
block that cites it. A plain `.txt` file is read by this crate
itself, and the corpus reading cuts its sentences and tokens here.

## Options of the mount

Written after the file's name, `text:hymn.md?notes=mounted`:

- `notes=mounted` puts the notes in the tree, each family under
  `footnotes` or `endnotes` at the root.
- `references=` takes the name of a citation standard (`cmos`,
  `ams`, `gost`, `gb7714`, `iso690`, `din1505`) and reads a
  reference list written to it as `bib` entries.

## Where it is used

Eleven format crates are built on it, `quarb-text-html` and
`quarb-text-docx` among them, and the web adapter `quarb-web`.
`qua`, the command-line tool, reads a document through them under
`text:`: `cargo install qua`. So do the session `quai`, the Python
package and the build for the browser. In Rust the model is
`quarb_text::TextModel`, on [docs.rs](https://docs.rs/quarb-text).

More in [Quarb Readings](https://quarb.org/spec/readings), the
specification of the text model.

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
