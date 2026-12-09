# quarb-metatheca

The metatheca adapter of [Quarb](https://quarb.org), one path
language over everything tree-shaped. A vault of
[metatheca](https://crates.io/crates/metatheca) keeps every state
it has been in, as a chain. The adapter reads the vault as it is
now and as it was at any state: the tree of paths, the entries
behind them and the chain itself.

```text
$ qua '/paths/book/*' mt:notesvault
/paths/book/arbors.md
/paths/book/index.md
/paths/book/queries.md

$ qua '/head | %(:::seq; ::at; :::short)' mt:notesvault
%(seq = 9; at = 2026-07-15T20:45:00Z; short = "cb50f68beeb2")

$ qua "/states/'~7'/paths//*<entry>" mt:notesvault
/states/cd0ab33542b2/paths/assets/tree.png
/states/cd0ab33542b2/paths/drafts/arbors.md
```

The target is `mt:` before the vault's directory. The root holds
four names. `paths` is the tree of paths at the head state, and
`entries` holds every entry at that state, also one that no path
leads to any more, which carries the trait `<orphan>`. `states` is
the chain, newest first, and `head` is another name for its first
state. A state holds `paths` and `entries` of its own, the vault
as it was then, so the third command lists what the vault held
seven states back.

A state is named by its hash, by a prefix of the hash, by an
instant, by `~N` for the Nth state before the head, or by
`current`. The link `->previous` leads from a state to the one
before it, so `/head(->previous)+` walks the chain. The content of
an entry is its value, and its facts are its properties: `::mime`,
`::size`, `::path` and `::paths` for the core ones, and a fact of
any other kind under its quoted name, `::'note/status'`. The
children of an entry are the events of its history, oldest first,
each with the instant of its state at `::at`. The head is fixed
when the vault is mounted, and the adapter never writes.

## Where it is used

`qua`, the command-line tool, mounts an `mt:` target through this
crate: `cargo install qua`. In Rust the adapter is
`quarb_metatheca::MetathecaAdapter`, on
[docs.rs](https://docs.rs/quarb-metatheca).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
