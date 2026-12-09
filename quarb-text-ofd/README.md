# quarb-text-ofd

The text adapter for OFD of [Quarb](https://quarb.org), one path
language over everything tree-shaped. An OFD file, the Open
Fixed-layout Document of the standard GB/T 33190, is read from
what it declares: the outline gives the sections, and the text is
`line` nodes with their place on the page. The target is the file
under the prefix `text:`, as in `text:invoice.ofd`.

The format is a zip of XML. An entry file names the documents, a
document lists its pages and its outline, and a page holds the
text, path and image objects placed on it. An entry of the outline
is a section, with its title as the section's `::lemma`, and a
section holds the lines from its destination to the next entry's.
Text before the first destination stays at the root. A document
with no outline is `page` nodes that hold their lines.

A `line` is the text a page shows on one baseline, from left to
right, and a gap between two pieces of it reads as a space. It
carries `:::page`, and `:::x`, `:::y`, `:::width`, `:::height` and
`:::baseline` in millimetres. The text of a template page joins
the lines of the page that draws it. The format declares no
paragraph, and none is made.

The document's node carries `::title`, `::author`, `::tags` and
`::published`, and the record `::head`, every entry of the file's
document information under the name the file writes. Without the
prefix the file mounts as the archive it is.

## Where it is used

`qua`, the command-line tool, mounts an `.ofd` file under `text:`
through this crate: `cargo install qua`. In Rust the adapter is
`quarb_text_ofd::OfdText`, which `quarb_text_ofd::parse` returns,
on [docs.rs](https://docs.rs/quarb-text-ofd).

More in [Quarb Readings](https://quarb.org/spec/readings), under
OFD.

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
