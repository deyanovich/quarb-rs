# quarb-xml

The XML adapter of [Quarb](https://quarb.org), one path language
over everything tree-shaped. A well-formed XML document is read as
its tree of elements: an element is a node named by its tag, an
attribute is a property, and the text of an element is its value.

```text
$ cat shelf.xml
<?xml version="1.0" encoding="UTF-8"?>
<shelf xmlns:dc="http://purl.org/dc/elements/1.1/" room="east">
  <author id="homer" born="unknown">Homer</author>
  <author id="hesiod">Hesiod</author>
  <scroll pages="24" by="homer">
    <dc:title>Iliad</dc:title>
    <note>read <em>aloud</em> at the festival</note>
  </scroll>
  <scroll pages="24" by="homer">
    <dc:title>Odyssey</dc:title>
  </scroll>
  <scroll pages="1" by="hesiod">
    <dc:title>Theogony</dc:title>
  </scroll>
</shelf>

$ qua '/shelf/scroll[::pages > 10] @| count' shelf.xml
2

$ qua '/shelf/scroll | %(title = /*[:::local-name = "title"]::; by = ::by-->::)' shelf.xml
%(title = "Iliad"; by = "Homer")
%(title = "Odyssey"; by = "Homer")
%(title = "Theogony"; by = "Hesiod")
```

The file is at <https://data.quarb.org/adapters/shelf.xml>.

A tag is taken as it is written, so a prefixed name stands in
quotes, `'dc:title'`, and `:::local-name` and `:::ns-prefix` are
its two parts. An attribute that holds the `id` of another element
resolves to it with `-->`. Beside a number, an attribute that
writes one is read as it, in a comparison and in arithmetic.
Parsing is strict: a document that is not well formed is an error.

## Options of the mount

Written after the file's name, `FILE.xml?encoding=latin1`:

- `encoding=` for a file that is not UTF-8 and declares no
  encoding.

## Where it is used

`qua`, the command-line tool, mounts an `.xml` file through this
crate: `cargo install qua`. So do the session `quai`, the Python
package and the build for the browser. In Rust the adapter is
`quarb_xml::XmlAdapter`, on [docs.rs](https://docs.rs/quarb-xml).

More on [the XML adapter](https://quarb.org/adapters/xml.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
