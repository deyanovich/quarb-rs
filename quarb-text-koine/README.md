# quarb-text-koine

The koine adapter of [Quarb](https://quarb.org), one path language
over everything tree-shaped. It reads a document through atrep, a
semantic markup language: an atrep file as it stands, and a file
of another format through atrep's importers. What comes out is the
text model, the document a reader sees in sections, paragraphs,
lists and notes, as under the prefix `text:`.

```text
$ qua '//section @| outline(:depth; ::lemma)' koine:office/iliad.docx
Book the First
  Argument
  The Quarrel
Book the Second
  Argument

$ qua '^\footnote @| count' koine:office/iliad.docx
6
```

The file is at <https://data.quarb.org/recipes/office/iliad.docx>.
Its footnotes stand outside the tree, where the metadata step `^\`
gathers them.

The prefix `koine:` asks for this route. It takes an atrep file
(`.atd`, `.atk`) and the formats atrep imports, Markdown, HTML,
reStructuredText, Org, djot and Word among them, and the XML of
TEI, DocBook, JATS, USX, OSIS and FictionBook. An XML file is
recognized by what it declares, its namespace, its DOCTYPE or its
root element, and nothing is guessed. A format with no importer is
refused, and the refusal names the reading that works. An importer
refuses what it does not know as well: a web page with a `header`
element is refused here, and `text:` reads it. Under `text:` this
crate reads the atrep, FictionBook and BibTeX files and the XML
editions, and the literary reading, `lit:`, is built on it.

## Options of the mount

Written after the file's name, `koine:FILE?format=tei`:

- `format=` names the format where the file's name and content do
  not say it: `md`, `html`, `rst`, `org`, `djot`, `docx`, `tei`,
  `docbook`, `jats`, `usx`, `osis`, `fb2`, `usfm`, `dsl` or `atd`.
- `notes=mounted` puts the notes in the tree.

## Where it is used

`qua`, the command-line tool, mounts a `koine:` target through
this crate: `cargo install qua`. So does the session `quai`. In
Rust the entries are `quarb_text_koine::parse_file` for an atrep
file and one function for each import, on
[docs.rs](https://docs.rs/quarb-text-koine).

More in [Quarb for Text](https://quarb.org/guides/text.html#the-koine-route-today).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
