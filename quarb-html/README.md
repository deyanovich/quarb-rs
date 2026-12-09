# quarb-html

The HTML adapter of [Quarb](https://quarb.org), one path language
over everything tree-shaped. A page is read as its markup tree,
parsed as a browser parses it: an element is a node named by its
tag, with its attributes as properties and its text as its value.

```text
$ cat catalogue.html
<!doctype html>
<title>The East Room</title>
<h1 id="top">The East Room</h1>
<p class="lead">Scrolls kept by <a href="#keeper">the keeper</a>, shelf by shelf.</p>
<h2 id="epic">Epic</h2>
<ul>
  <li class="scroll long">Iliad</li>
  <li class="scroll long">Odyssey</li>
  <li class="scroll">Margites</li>
</ul>
<h2 id="keeper">The keeper</h2>
<p>Callimachus, who wrote the <em>Pinakes</em>. <a href="#top">Back to the top</a></p>
<table>
  <tr><th>Shelf</th><th>Scrolls</th></tr>
  <tr><td>Epic</td><td>3</td></tr>
  <tr><td>Lyric</td><td>0</td></tr>
</table>

$ qua '//*<heading> | %(:name; ::id; text = ::)' catalogue.html
%(name = "h1"; id = "top"; text = "The East Room")
%(name = "h2"; id = "epic"; text = "Epic")
%(name = "h2"; id = "keeper"; text = "The keeper")

$ qua '//a | %(::href; text = ::; to = ::href-->:name)' catalogue.html
%(href = "#keeper"; text = "the keeper"; to = "h2")
%(href = "#top"; text = "Back to the top"; to = "h1")
```

The file is at <https://data.quarb.org/adapters/catalogue.html>.

The tags a page leaves out are there, `html`, `head` and `body`. An
element carries its tag as a trait, with `<block>` or `<inline>`
beside it, `<heading>` on `h1` to `h6`, `<link>` on an anchor with
an address and `<tabula>` on a table, which `| #` reads as a table.
An anchor whose address is a fragment resolves with `-->` to the
element of that `id`. The prefix `text:` reads the file as a document.

## Where it is used

`qua`, the command-line tool, mounts an `.html` or an `.htm` file
through this crate: `cargo install qua`. So do the session `quai`,
the Python package and the build for the browser. In Rust the
adapter is `quarb_html::HtmlAdapter`, on
[docs.rs](https://docs.rs/quarb-html).

More on [the HTML adapter](https://quarb.org/adapters/html.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
