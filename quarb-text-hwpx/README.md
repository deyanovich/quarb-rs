# quarb-text-hwpx

The text adapter for Hangul Word Processor documents of
[Quarb](https://quarb.org), one path language over everything
tree-shaped. An `.hwpx` file, the zip of XML that Hancom's office
writes, is read as the document a reader sees: sections,
paragraphs, lists, tables and notes, each taken from what the file
declares. The target is the file under the prefix `text:`, as in
`text:report.hwpx`.

A paragraph is a heading where its paragraph property declares an
outline heading, and the declared level is the heading's depth.
The name of a style is never consulted. A list is a run of
paragraphs whose property declares a numbering or a bullet, nested
by the declared level. A table is a list of rows that carries the
trait `<tabula>`, and its header is the cells declared as header
cells.

A footnote or an endnote is a note outside the tree, reached by an
edge from the paragraph that calls it. A hyperlink field is a
`ref` node. Tracked changes are read as accepted: an insertion is
text and a deletion is gone. Headers, footers, pictures, drawings,
text boxes and equations are not read.

The document's node carries what the package file declares:
`::title`, `::author`, `::description`, `::tags`, `::published`
and `::lang`, and the record `::head` with every entry under the
name the file writes. Without the prefix the file mounts as the
archive it is. The binary `.hwp` file of HWP 5 is read into the
same model.

## Where it is used

`qua`, the command-line tool, mounts an `.hwpx` or an `.hwp` file
under `text:` through this crate: `cargo install qua`. In Rust the
entries are `quarb_text_hwpx::parse` and
`quarb_text_hwpx::parse_hwp`, which return the `TextModel` of
`quarb-text`, on [docs.rs](https://docs.rs/quarb-text-hwpx).

More in [Quarb for Text](https://quarb.org/guides/text.html#sec:formats).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
