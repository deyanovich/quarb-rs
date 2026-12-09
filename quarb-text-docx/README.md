# quarb-text-docx

The text adapter for Word documents of [Quarb](https://quarb.org),
one path language over everything tree-shaped. A `.docx` file is
read as the document a reader sees: sections, paragraphs, lists,
quotations, tables and notes. Every structure is taken from what
the file declares, and nothing is guessed from how a paragraph
looks.

```text
$ qua '//section | %(::lemma; :depth)' text:pinakes.docx
%(lemma = "The Pinakes"; depth = 1)
%(lemma = "The epic shelf"; depth = 2)
%(lemma = "The lyric shelf"; depth = 2)

$ qua '//*<tabula> | #' text:pinakes.docx
#(@(scroll; lines);
  %("Iliad"; 15693);
  %("Theogony"; 1022))

$ qua '^\*<note>::' text:pinakes.docx
The tables filled a hundred and twenty scrolls.
```

The file is at <https://data.quarb.org/adapters/pinakes.docx>, a
short catalogue: a title, two shelves under their headings, a
list, a quotation, a table and one footnote.

The prefix `text:` before a `.docx` file asks for this reading.
Without it the file mounts as the archive of XML parts it is. A
paragraph is a heading where it carries an outline level, on
itself or through its style, and no style's name makes one. A list
is a run of paragraphs that share a numbering. A table's header is
the row the file marks as one. Tracked changes are read as
accepted. A footnote or an endnote is a note outside the tree: an
edge leads to it from its paragraph, and the metadata step `^\`
finds it. The document's node carries `::title`, `::author` and
the record `::head`. Headers, footers and comments are not read.

## Where it is used

`qua`, the command-line tool, mounts a `.docx` file under `text:`
through this crate: `cargo install qua`. So does the session
`quai`. In Rust the entry is `quarb_text_docx::parse`, which
returns the `TextModel` of `quarb-text`, on
[docs.rs](https://docs.rs/quarb-text-docx).

More on [the text adapter for Word documents](https://quarb.org/adapters/text-docx.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
