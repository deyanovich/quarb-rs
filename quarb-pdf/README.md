# quarb-pdf

The PDF adapter of [Quarb](https://quarb.org), one path language
over everything tree-shaped. A PDF is read as its own object graph:
every indirect object is a node, an entry of its dictionary is a
property or a child, and a reference from one object to another is
a crosslink.

```text
$ qua '/objects/catalog->Pages->Kids @| count' whitewash.pdf
3

$ qua '/objects/page | %(::id; parent = ->Parent::id)' whitewash.pdf
%(id = "3 0"; parent = "2 0")
%(id = "4 0"; parent = "2 0")
%(id = "11 0"; parent = "2 0")

$ qua '/objects/font | %(::id; ::BaseFont)' whitewash.pdf
%(id = "7 0"; BaseFont = "Helvetica")
```

The file is at <https://data.quarb.org/articles/what-the-document-declares/whitewash.pdf>.

The root holds two nodes. `trailer` is the trailer dictionary, and
`objects` holds every indirect object. An object is named by the
`/Type` it declares, in small letters, such as `catalog`, `pages`,
`page` or `font`, and `object` where it declares none. Its property
`::id` is its number and its generation, as in `3 0`.

An entry that holds a scalar is a property of its object. A
dictionary or an array written in place is a child named by its
key, and the elements of an array are named `item`. A reference is
a crosslink labelled by its key: `->Root` and `->Info` leave the
trailer, `->Kids` goes from a `pages` object to its pages,
`->Parent` goes back, and `<-Parent` finds the pages again. A
reference inside an array leaves the object that owns the array,
under the array's key. A stream object tells `:::stream-length`, a
quantity of bytes.

This reading is for inspection: the fonts, the annotations, the
objects a page refers to. The document a reader sees, its outline,
its pages and its lines, is the reading of the prefix `text:`,
through the crate `quarb-text-pdf`.

## Where it is used

`qua`, the command-line tool, mounts a `.pdf` file through this
crate: `cargo install qua`. In Rust the adapter is
`quarb_pdf::PdfAdapter`, on [docs.rs](https://docs.rs/quarb-pdf).

More in [What the document declares](https://quarb.org/articles/what-the-document-declares.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
