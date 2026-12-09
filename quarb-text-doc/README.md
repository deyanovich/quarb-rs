# quarb-text-doc

The legacy Word adapter of [Quarb](https://quarb.org), one path
language over everything tree-shaped. A `.doc` file, the binary
format of Word 97 to 2003, is read as its text: the paragraphs,
the footnotes, and the title and the author the file declares.
The target is the file under the prefix `text:`, as in
`text:thesis.doc`.

The text is taken from the file's piece table. Each piece is in
UTF-16 or in the code page of the document's language, and it is
decoded as the file says. A paragraph ends at a paragraph mark, or
at the mark of a table cell or row. A field keeps its result and
drops its instruction. Page breaks, pictures and objects are no
text.

A footnote is a note outside the tree, reached by the edge
`->footnote` from the paragraph that holds its mark. The summary
information declares the document's `::title` and `::author`, and
is the record `::head` of the document's node.

Outline levels, lists, tables, tracked changes, bookmarks,
hyperlinks and endnotes are not read, so the document has
paragraphs and no sections. A plain-text file named `.doc` is
recognized by its first bytes and read as plain text.

## Where it is used

`qua`, the command-line tool, mounts a `.doc` file under `text:`
through this crate: `cargo install qua`. So does the session
`quai`. In Rust the entry is `quarb_text_doc::parse`, which
returns the `TextModel` of `quarb-text`, on
[docs.rs](https://docs.rs/quarb-text-doc).

More in [Quarb for Text](https://quarb.org/guides/text.html#sec:formats).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
