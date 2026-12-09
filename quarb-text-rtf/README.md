# quarb-text-rtf

The text adapter for Rich Text Format of
[Quarb](https://quarb.org), one path language over everything
tree-shaped. An `.rtf` file is read as the document a reader sees:
sections, paragraphs, lists, tables and notes, each taken from
what the file's control words declare.

```text
$ qua '//section @| outline(:depth; ::lemma)' text:office/iliad.rtf
Book the First
  Argument
  The Quarrel
Book the Second
  Argument

$ qua '^::title' text:office/iliad.rtf
The Iliad of Homer
```

The file is at <https://data.quarb.org/recipes/office/iliad.rtf>.

The prefix `text:` before an `.rtf` file asks for this reading. A
paragraph is a heading where it carries an outline level, on
itself or through its style, and no style's name makes one. Lists
come from the file's list table, and a table's header is the rows
it declares as header rows. A footnote group is a note outside the
tree, reached by an edge from its paragraph. A hyperlink field is
a `ref` node. Revisions are read as accepted. The info group
declares `::title` and `::author`, and is the record `::head` of
the document's node. The code page the file names is the encoding
its bytes are read in, and `^:::encoding` answers it. Headers,
footers, pictures and shapes are not read.

## Where it is used

`qua`, the command-line tool, mounts an `.rtf` file under `text:`
through this crate: `cargo install qua`. So does the session
`quai`. In Rust the entry is `quarb_text_rtf::parse`, which
returns the `TextModel` of `quarb-text`, on
[docs.rs](https://docs.rs/quarb-text-rtf).

More in [Quarb for Text](https://quarb.org/guides/text.html#sec:formats).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
