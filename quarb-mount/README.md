# quarb-mount

The mount adapter of [Quarb](https://quarb.org), one path language
over everything tree-shaped. It puts several sources under one
root, each as a child with a name, so one query reads them all and
a correlation relates a node of one to a node of another.

It is a part of the engine and no door to a source of its own:
`qua`, the session behind `quai` and the Python package mount
their sources through it, whatever adapter reads each. Its work
shows wherever a command names more than one source:

```text
$ qua '//row @| count' ships.csv allies.tsv
7

$ qua '/s/row[1] | ::leader' s=ships.csv a=allies.tsv
Agamemnon

$ qua '/db/scrolls/* <=> /x/shelf/scroll[/*[:::local-name = "title"]:: = $$0::title]
       | %(::title; pages = $$1::pages)' db=library.db x=shelf.xml
%(title = "Iliad"; pages = "24")
%(title = "Odyssey"; pages = "24")
%(title = "Theogony"; pages = "1")
```

The four files are at <https://data.quarb.org/adapters/ships.csv>,
with `allies.tsv`, `library.db` and `shelf.xml` beside it.

A source is named by its file's stem, or by the name written
before an equals sign, `s=ships.csv`. The root has no name, and
the root of every source bears the name of its mount. Two sources
do not share a name: the second is refused. A deep step from the
root reads every source, so the rows of two files are one context
in the first command. In the third a database and an XML file
meet on a title, with no step of the query naming a format.

A source that a model file declares, `mount ships=ships.csv;`, is
opened when a query first reaches it, so a model may name more
sources than one query reads.

## Where it is used

`qua` is the command-line tool: `cargo install qua`. In Rust the
adapter is `quarb_mount::MountAdapter`, over a list of `Mount`s,
and a `Latent` is a mount that opens when it is first reached, on
[docs.rs](https://docs.rs/quarb-mount).

More on [the mount adapter](https://quarb.org/adapters/mount.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
