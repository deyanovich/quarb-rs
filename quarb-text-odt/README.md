# quarb-text-odt

The text adapter for OpenDocument Text of
[Quarb](https://quarb.org), one path language over everything
tree-shaped. An `.odt` file is read as the document a reader sees:
sections, paragraphs, lists, quotations, tables and notes, each
taken from what the file declares. A flat `.fodt` file and an
OpenOffice.org `.sxw` file are read by the same rules.

```text
$ qua '//section | %(::lemma; :depth)' text:pinakes.odt
%(lemma = "The Pinakes"; depth = 1)
%(lemma = "The epic shelf"; depth = 2)
%(lemma = "The lyric shelf"; depth = 2)

$ qua '/section/paragraph::' text:pinakes.odt
Callimachus drew up the tables of the library.
The library stood at Alexandria.

$ qua '^ | %(::title; ::author)' text:pinakes.odt
%(title = "The Pinakes"; author = "Callimachus")
```

The file is at <https://data.quarb.org/adapters/pinakes.odt>, a
short catalogue: a title, two shelves under their headings, a
list, a quotation, a table and one footnote.

The prefix `text:` asks for this reading, and without it an `.odt`
file mounts as the archive it is. A heading is the format's
heading element with the outline level written on it, or a
paragraph whose style declares one, and no style's name makes one.
A list is ordered or unordered by its style, and a table's header
is the rows the file declares as header rows. Tracked changes are
read as accepted: the second paragraph above carries one, which
replaces Pergamum with Alexandria. A note stands outside the tree,
reached by an edge from its paragraph. A bookmark that opens a
block names it as its `::onym`. Frames, drawings, text boxes and
annotations are not read.

## Where it is used

`qua`, the command-line tool, mounts an `.odt`, `.fodt` or `.sxw`
file under `text:` through this crate: `cargo install qua`. So
does the session `quai`. In Rust the entry is
`quarb_text_odt::parse`, which returns the `TextModel` of
`quarb-text`, on [docs.rs](https://docs.rs/quarb-text-odt).

More on [the text adapter for OpenDocument Text](https://quarb.org/adapters/text-odt.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
