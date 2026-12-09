# quarb-open

The opener of [Quarb](https://quarb.org), one path language over
everything tree-shaped. It holds one `open` for every target the
tools take: a file by its extension or by its content, a
directory, an archive, a database, a reading prefix such as
`text:` or `json2:`, and the schemes of the services, `kafka://`,
`neo4j://`, `github:` and the rest.

It is a part of the engine and no adapter. `qua`, the session
behind `quai` and the Python package all mount through it, so a
target opens the same way in each. It is built on the adapter
crates, one for each kind of source. Its work shows wherever a
target is named:

```text
$ qua '//h2::' pinakes.md
Epic
The keeper

$ qua '//section @| outline(:depth; ::lemma; --style="1.")' text:pinakes.md
1 The Pinakes
  1.1 Epic
  1.2 The keeper

$ qua '/* | %(:name; :n-children)' ships.csv allies.tsv shelf.xml
%(name = "ships"; n-children = 5)
%(name = "allies"; n-children = 2)
%(name = "shelf"; n-children = 1)
```

The first file is at <https://data.quarb.org/adapters/pinakes.md>,
and the three of the last command stand beside it.

The extension sends `pinakes.md` to the Markdown adapter, and the
prefix `text:` asks for another reading of the same file. In the
last command each of three files opens through its own adapter.
The options of a mount are read here as well. `?encoding=` comes
off a target before it is opened, and the root of the mount then
answers `:::encoding` with the encoding the read took:
`windows-1252` for `?encoding=latin1`.

## Where it is used

`qua` is the command-line tool: `cargo install qua`. In Rust the
function is `quarb_open::open_target`, on
[docs.rs](https://docs.rs/quarb-open). The feature `heavy`, on by
default, holds the databases with large builds or client libraries
and the services billed by the bytes read. The feature `kuzu` adds
the embedded graph database Kùzu.

More in [the catalog of adapters](https://quarb.org/adapters.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
