# quarb-atrep

The atrep adapter of [Quarb](https://quarb.org), one path language
over everything tree-shaped. An atrep document is semantic markup
that declares its dialect on its first line. The document is read
by that dialect: a node is a construct of the document under the
name its dialect gives it, and a reference is a crosslink to what
it names.

```text
$ qua '//section | %(::taxis; ::lemma; ::onym)' essay.atd
%(taxis = 1; lemma = "Origins"; onym = "origins")
%(taxis = 2; lemma = "Design"; onym = "design")

$ qua '//ref->ref::lemma' essay.atd
Design
Origins

$ qua '//*<dangling> | %(:name; ::target)' essay.atd
%(name = "ref"; target = "vaporware")
```

The file is at <https://data.quarb.org/guides/essay.atd>.

An `.atd` source and an `.atk` file, the canonical form atrep
writes, mount the same way. A block's head and foot are its
`::lemma` and `::hypograph`, `::taxis` is its ordinal, `::onym` is
its label as written, and the bare `::` is its text. A reference
is an edge under the name of its construct, `->ref` or
`->footnote`, and `<-` answers what points at a node. A reference
whose target is missing keeps its node, carries the trait
`<dangling>` and has no edge. A note's callout carries `<deixis>`
and its body `<note>`. On the root, `:::dialect` names the
dialect.

This mount keeps the names of the file's dialect. The same file as
the document a reader sees, under the names every format shares,
is `text:essay.atd` or `koine:essay.atd`, through
`quarb-text-koine`.

## Where it is used

`qua`, the command-line tool, mounts an `.atd` or an `.atk` file
through this crate: `cargo install qua`. In Rust the adapter is
`quarb_atrep::AtrepAdapter`, on
[docs.rs](https://docs.rs/quarb-atrep).

More in [Quarb for Text](https://quarb.org/guides/text.html#sec:native).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
