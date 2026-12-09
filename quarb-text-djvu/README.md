# quarb-text-djvu

The text adapter for DjVu of [Quarb](https://quarb.org), one path
language over everything tree-shaped. A DjVu file is a scanned
book: page images, and under them a text layer of what was
recognized on each page. The file is read as that layer: its
pages, and in each page the zones the layer declares, each with
its place on the page.

```text
$ qua '^ | %(:::n-pages; :::text-layer; ::title)' text:demon-1824.djvu
%(n-pages = 3; text-layer = true; title = "Demon")

$ qua '//*:name @| unique' text:demon-1824.djvu
page
column
paragraph
line

$ qua '/page[2]//line | %(t = ::; :::y; :::x; :::width) @| [5..8]' text:demon-1824.djvu
%(t = "Когда еще ынЪ были новы"; y = 457; x = 72; width = 348)
%(t = "Вев наслажденья быция:"; y = 494; x = 73; width = 320)
%(t = "И взоры дЪвъ и шумъ дубровы"; y = 533; x = 73; width = 415)
%(t = "И ночью пънье соловья;"; y = 570; x = 72; width = 315)
```

The file is at <https://data.quarb.org/recipes/demon-1824.djvu>.
It is three pages of an almanac of 1824, and its text is what the
recognition read there, misreadings among it.

The prefix `text:` before a `.djvu` or `.djv` file asks for this
reading, and a mount without it is refused with a line that names
it. A zone is named as the layer names it, `column`, `region`,
`paragraph` or `line`, and the words are a line's text. Every zone
carries `:::page`, `:::x`, `:::y`, `:::width` and `:::height`, in
the pixels of its page. A page with no text layer has no zones,
and `:::text-layer` says so. Where the file has an outline, its
bookmarks are sections that hold the pages. No recognition is run
and no zone is guessed.

## Where it is used

`qua`, the command-line tool, mounts a `.djvu` file under `text:`
through this crate: `cargo install qua`. In Rust the adapter is
`quarb_text_djvu::DjvuText`, which `quarb_text_djvu::parse_file`
returns, on [docs.rs](https://docs.rs/quarb-text-djvu).

More in the recipe [Scanned pages](https://quarb.org/recipes/scanned-pages.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
