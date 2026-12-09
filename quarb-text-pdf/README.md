# quarb-text-pdf

The text adapter for PDF of [Quarb](https://quarb.org), one path
language over everything tree-shaped. A PDF is read from what it
declares, and nothing is guessed: the outline gives the sections,
and the text is `line` nodes, each with the page it is on and
where it stands there.

```text
$ qua '//section::lemma' text:whitewash.pdf
The fence
Ben Rogers
Index

$ qua '//section[::lemma = "Ben Rogers"]/line | %(text = ::; :::page)' text:whitewash.pdf
%(text = "Tom went on whitewashing with slow care and paid no heed."; page = 2)

$ qua '//section[::lemma = "Index"]/line::' text:whitewash.pdf
fence, 1
whitewash, 2
```

The file is at <https://data.quarb.org/articles/what-the-document-declares/whitewash.pdf>.

A bookmark of the outline is a section, with the bookmark's title
as the section's `::lemma`, and the bookmarks nest as the outline
nests them. A section holds the lines from its bookmark's place to
the next one's. Lines before the first bookmark stay at the root.
A PDF with no outline is `page` nodes that hold their lines.

A `line` is the text a page shows on one baseline, from left to
right. It carries `:::page`, and `:::x` and `:::y` in points. The
format declares no paragraph and none is made, so `//paragraph`
finds nothing and the corpus reading refuses the file. Text set in
a composite font that has no map to characters is left out.

The document's node carries the record `::head`, the file's
information dictionary under the names it writes, with `::title`
and `::author` beside it. Without the prefix a PDF mounts as its
object graph, through `quarb-pdf`.

## Where it is used

`qua`, the command-line tool, mounts a `.pdf` file under `text:`
through this crate: `cargo install qua`. In Rust the adapter is
`quarb_text_pdf::PdfText`, which `quarb_text_pdf::parse` returns,
on [docs.rs](https://docs.rs/quarb-text-pdf).

More in [Quarb for Text](https://quarb.org/guides/text.html#sec:formats).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
