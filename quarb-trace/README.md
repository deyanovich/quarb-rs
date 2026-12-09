# quarb-trace

The trace contract of [Quarb](https://quarb.org), one path
language over everything tree-shaped. A trace is the record of one
query's evaluation, made for a program that draws it: the part of
the arbor in view, the stages of the query, the threads, and where
every thread stood after each stage.

It is a part of the engine and no adapter. The crate holds the
types of that record and the writer that puts it out as one kaiv
document, under the contract's name, `quarb/trace`. The engine
fills the record and a renderer reads the document, so the crate
uses no other crate of the workspace and reads nothing back.

A `Payload` holds:

- `Meta`, the contract with its version, the query, the adapter
  and the source.
- `Arbor`, the nodes in view and the edges between them, each a
  tree edge or a crosslink.
- The `Stage`s of the query in order, each of a kind: a step, a
  projection, an aggregation, a group, a filter or a command.
- The `Thread`s, each with the stage it was born at and its fate,
  and the `Group`s that gather them.
- A `Snapshot` after each stage, with the `Position` of every
  thread there and a `Ribbon` for each edge the threads crossed.
- `Lookahead`, the verdicts of a stage that is tried and not yet
  taken: the preview of a filter.
- A `Window` over a long list of results, with a `Stub` on either
  side that counts what is left out.

The order and the types of the fields follow the contract's schema
line for line, so a document this crate writes is valid under it.

## Where it is used

The engine fills a payload in `quarb::trace::trace`, and a session
in `quarb_session::Doc::trace`. In Rust the record is
`quarb_trace::Payload`, and its method `to_kaiv` writes the
document, on [docs.rs](https://docs.rs/quarb-trace).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
