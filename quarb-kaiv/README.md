# quarb-kaiv

The kaiv adapter of [Quarb](https://quarb.org), one path language
over everything tree-shaped. kaiv is a notation for typed data. In
its canonical form every value stands on a line of its own, under
its whole path, and that path is a Quarb path as it is written. So
a document mounts with no mapping of names: a container is a node,
and a field is a typed property of its container.

```text
$ qua '/@hosts/*::name' fleet.kaiv
web-01
web-02
db-01

$ qua '/@hosts/*[::up_since > 2026-05-01]::name' fleet.daiv
web-01
web-02

$ qua '/@hosts/*::power @| sum' fleet.daiv
570.5_W

$ qua '/@hosts/0/power:dpid' fleet.daiv
scan-118
```

The two files are at <https://data.quarb.org/guides/fleet.kaiv> and
<https://data.quarb.org/guides/fleet.daiv>, one document as it was
written and in its canonical form.

A value keeps the type its line declares: an integer, a float, a
boolean or null, and a date or a time as an instant, which
compares on the timeline. A type that carries a unit, `!float:W`,
makes a quantity, so the sum above is in watts and a condition may
be written in any unit of the same dimension. The unit as written
stays at `:::unit`, and the name of a named type at `:::type`.

A field is also a child node of its container, and that node keeps
the provenance its line declares. The last command reads the id a
source gave the datum, and `:instant` reads when it was taken. A
file's first line declares its form: `.!kaiv` a document as it was
written, `.!daiv` the canonical form, `.!raiv` a relational
document. A file that declares none is refused. A document as it
was written, with its blocks, variables and imported types, is
compiled to the canonical form before it mounts. What `qua --kaiv`
writes mounts here again, so an answer is a source for the next
query.

## Where it is used

`qua`, the command-line tool, mounts a `.kaiv`, a `.daiv` or a
`.raiv` file through this crate: `cargo install qua`. So does the
session `quai`. In Rust the adapter is `quarb_kaiv::KaivAdapter`,
on [docs.rs](https://docs.rs/quarb-kaiv).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
