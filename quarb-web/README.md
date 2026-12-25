# quarb-web

The web adapter of [Quarb](https://quarb.org), one path language
over everything tree-shaped. A website is read as one arbor: its
pages stand under their directories, the links between them are
crosslinks, and under every page stands its text, in sections,
paragraphs and lists.

```text
$ qua '//page | %(::path; ::title)' web:mouseion
%(path = "keeper.html"; title = "The keeper")
%(path = "index.html"; title = "The Mouseion")
%(path = "shelves/epic.html"; title = "Epic")
%(path = "shelves/lyric.html"; title = "Lyric")

$ qua '//page[::path = "index.html"]->link | ::path' web:mouseion
shelves/epic.html
keeper.html

$ qua '//paragraph[:: *= "Homer"] | \\?page | ::path' web:mouseion
shelves/epic.html
```

The prefix `web:` stands before a directory of built pages or an
archive of one. The root holds `sites`, a site holds `pages`, and
the pages stand there as on the disk. A hyperlink in a page's body
is the edge `->link` to the page it names, and `<-link` walks it
back. A page carries `::path`, `::title`, `:::in-degree`,
`:::out-degree`, `:::redlinks` and `:::pagerank`, and a page that
nothing links to carries the trait `<orphan>`. The third query
above finds a paragraph anywhere on the site and goes up to its
page with `\\?page`.

## Options of the mount

Written after the target, `web:mouseion?base=https://mouseion.example/`:

- `base=` gives the address the site is named by. Without it the
  name is the address its pages declare as canonical, or
  `localhost`.
- `encoding=` for pages that are not UTF-8.

## Where it is used

`qua`, the command-line tool, mounts a `web:` target through this
crate: `cargo install qua`. So do the session `quai` and the build
for the browser. A site too large to read whole is indexed once
into a database by `quarb-web-ingest`, the binary this crate
builds under its feature `cli`, and `web:` before the database
runs the same queries. In Rust the adapter is
`quarb_web::WebAdapter`, on [docs.rs](https://docs.rs/quarb-web).

More on [the web adapter](https://quarb.org/adapters/web.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
