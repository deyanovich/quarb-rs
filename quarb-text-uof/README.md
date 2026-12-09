# quarb-text-uof

The text adapter for the Uniform Office Format of
[Quarb](https://quarb.org), one path language over everything
tree-shaped. A `.uot` file, a text of the standard GB/T 20916, is
read as the document a reader sees: sections, paragraphs, lists,
tables and notes, each taken from what the file declares. The
target is the file under the prefix `text:`, as in
`text:report.uot`.

The format writes its element names in Chinese: a paragraph is
`字:段落`, in the word-processing namespace `字:`. The names are
matched as written, whichever prefix a file binds. A file of the
first version of the format is one XML document, and a file of the
second is a zip package. Both are read by the same rules.

A paragraph is a heading where it declares an outline level, on
itself or through its paragraph style. A list is a run of
paragraphs that name an automatic numbering, ordered unless the
numbering declares a bullet. A table's header is the rows declared
as header rows. A footnote or an endnote is a note outside the
tree, reached by an edge from the paragraph that calls it. A
hyperlink is a `ref` node and a bookmark an `anchor`. Tracked
changes are read as accepted.

The document's node carries what the file's metadata declares:
`::title`, `::author`, `::tags` and `::published`, and the record
`::head` with every entry under the name the file writes. The
spreadsheet and presentation modules of the format are not read.
Without the prefix a file mounts as the XML or the archive it is.

## Where it is used

`qua`, the command-line tool, mounts a `.uot` or a `.uof` file
under `text:` through this crate: `cargo install qua`. In Rust the
entry is `quarb_text_uof::parse`, which returns the `TextModel` of
`quarb-text`, on [docs.rs](https://docs.rs/quarb-text-uof).

More in [Quarb for Text](https://quarb.org/guides/text.html#sec:formats).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
