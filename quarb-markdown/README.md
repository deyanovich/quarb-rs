# quarb-markdown

The Markdown adapter of [Quarb](https://quarb.org), one path
language over everything tree-shaped. A Markdown file is read as
its markup: the tree of elements its HTML rendering has, with a
node for each heading, paragraph, list, link and table.

```text
$ cat pinakes.md
# The Pinakes

A catalogue of the library in *one hundred and twenty* scrolls.
Callimachus wrote it. Every author has an entry.

## Epic

Homer comes first. See [the keeper's note](#the-keeper).

- Iliad
- Odyssey

## The keeper

| Keeper      | From |
|-------------|------|
| Zenodotus   | -284 |
| Callimachus | -260 |

$ qua '//a | %(::href; text = ::)' pinakes.md
%(href = "#the-keeper"; text = "the keeper's note")

$ qua '//table | #[:From < -270] | :Keeper' pinakes.md
@("Zenodotus")
```

The file is at <https://data.quarb.org/adapters/pinakes.md>.

A file is rendered as CommonMark, with tables and strikethrough,
and the result is read as the HTML adapter reads a page. A heading
is `h1` to `h6`, a list is `ul` or `ol` with `li` items, a link is
`a` with its address as a property, and a pipe table is a
`<tabula>`, which `| #` reads as a table. A YAML header at the top
of the file is the document's head: `title` is the `title` element
and every other key a `meta` element. The prefix `text:` reads the
same file as a document, with sections that hold their bodies.

## Where it is used

`qua`, the command-line tool, mounts a `.md` or a `.markdown` file
through this crate: `cargo install qua`. So do the session `quai`,
the Python package and the build for the browser. In Rust,
`quarb_markdown::parse` gives a `quarb_html::HtmlAdapter`, on
[docs.rs](https://docs.rs/quarb-markdown).

More on [the Markdown adapter](https://quarb.org/adapters/markdown.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
