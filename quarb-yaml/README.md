# quarb-yaml

The YAML adapter of [Quarb](https://quarb.org), one path language
over everything tree-shaped. A YAML document is read as the tree of
the JSON adapter: mappings, sequences and scalars are nodes, each
named by its key or by its ordinal, counted from one.

```text
$ cat room.yaml
# The east room of the library.
library: Alexandria
open: true
founded: -283
keeper: &callimachus
  name: Callimachus
  since: -260
acting: *callimachus
shelves:
  - subject: epic
    scrolls: [Iliad, Odyssey]
  - subject: lyric
    scrolls: []
    note: ~
motto: |
  A house of the Muses.
  Open to all who read.
years:
  -283: founded
  -48: burned

$ qua '/acting | %(::name; ::since)' room.yaml
%(name = "Callimachus"; since = -260)

$ qua '/years/* | %(:name; what = ::)' room.yaml
%(name = "-283"; what = "founded")
%(name = "-48"; what = "burned")
```

The file is at <https://data.quarb.org/adapters/room.yaml>.

A key that holds a scalar is also a property of its mapping. An
alias reads as the value its anchor names, and a key that is a
number, a boolean or null is named by the text it is written as. A
file of several documents has the list of them at its root. The
prefix `yaml2:` takes the property reading of the JSON adapter.

## Where it is used

`qua`, the command-line tool, mounts a `.yaml` or a `.yml` file
through this crate: `cargo install qua`. So do the session `quai`,
the Python package and the build for the browser. In Rust,
`quarb_yaml::parse` reads a text into a `quarb_json::JsonAdapter`,
on [docs.rs](https://docs.rs/quarb-yaml).

More on [the YAML adapter](https://quarb.org/adapters/yaml.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
