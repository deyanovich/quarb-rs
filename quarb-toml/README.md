# quarb-toml

The TOML adapter of [Quarb](https://quarb.org), one path language
over everything tree-shaped. A TOML document is read as the tree of
the JSON adapter: every table and every value is a node, named by
its key, and a key that holds a scalar is also a property of its
table.

```text
$ cat room.toml
# The east room of the library.
library = "Alexandria"
open = true
founded = -283
catalogued = 2026-01-05
keeper.name = "Callimachus"
keeper.since = -260
door = { side = "east", width = 2.5 }

[hours.summer]
opens = 08:00:00

[[shelves]]
subject = "epic"
scrolls = ["Iliad", "Odyssey"]

[[shelves]]
subject = "lyric"
scrolls = []

$ qua '/keeper | %(::name; ::since)' room.toml
%(name = "Callimachus"; since = -260)

$ qua '/shelves/* | %(:name; ::subject; n = /scrolls:::length)' room.toml
%(name = "1"; subject = "epic"; n = 2)
%(name = "2"; subject = "lyric"; n = 0)
```

The file is at <https://data.quarb.org/adapters/room.toml>.

A table header, a dotted key and an inline table all make a nested
table: a node with no trait, whose `:::type` is `table`. An array of
tables is one `<list>` node, its `:::type` `array`, and its tables
are named by ordinal, counted from one. An offset date-time is an
instant. A local date-time, a local date and a local time are read
as the text they are written as. The prefix `toml2:` takes the
property reading of the JSON adapter.

## Where it is used

`qua`, the command-line tool, mounts a `.toml` file through this
crate: `cargo install qua`. So do the session `quai`, the Python
package and the build for the browser. In Rust, `quarb_toml::parse`
reads a text into a `quarb_json::JsonAdapter`, on
[docs.rs](https://docs.rs/quarb-toml).

More on [the TOML adapter](https://quarb.org/adapters/toml.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
