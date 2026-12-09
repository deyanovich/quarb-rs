# quarb-text-epub

The text adapter for EPUB of [Quarb](https://quarb.org), one path
language over everything tree-shaped. A book is read as one
document: the chapters its spine lists, in that order, each read
as the text adapter for HTML reads a page, with one tree of
sections over them all.

```text
$ qua '//section::lemma' text:whitewash.epub
The fence

$ qua '//*<noteref>->footnote::' text:whitewash.epub
Thirty yards of board fence nine feet high.

$ qua '//*<asideref>->aside::' text:whitewash.epub
Sighing, he dipped his brush.
```

The file is at <https://data.quarb.org/articles/what-the-document-declares/whitewash.epub>.
It is a short chapter of *The Adventures of Tom Sawyer*, with a
footnote and a marginal aside. The second query goes from the
block that calls a note to the note, and the third from a block to
its aside.

The prefix `text:` before an `.epub` file asks for this reading.
Without it the book mounts as the archive it is, its XHTML read as
markup. The chapters' own headings open the sections, and under
them stand paragraphs, lists, quotations and tables. A note is
read where the book declares one in the `epub:type` vocabulary: it
stands outside the tree, and an edge leads to it from the block
that calls it. A spine item marked `linear="no"`, the navigation
document and a page that is not XHTML are skipped. The metadata of
the package is the record `::head` of the document's node, under
the names the package writes, `::head:"dc:title"` among them, with
`::title` and `::author` beside it.

## Where it is used

`qua`, the command-line tool, mounts an `.epub` file under `text:`
through this crate: `cargo install qua`. It is built on
`quarb-text-html`. In Rust the entry is `quarb_text_epub::parse`,
which returns the `TextModel` of `quarb-text`, on
[docs.rs](https://docs.rs/quarb-text-epub).

More in [Quarb for Text](https://quarb.org/guides/text.html#sec:formats).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
