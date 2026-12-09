# quarb-lsp

The language server of [Quarb](https://quarb.org), one path
language over everything tree-shaped. It serves an editor in which
a query is being written: diagnostics for a query that does not
parse, and completion of the words that may stand at the cursor.

Both come from the engine itself. A diagnostic is the refusal of
the engine's own parser, so what is refused in the editor is
refused by `qua` in the same words, placed at the character where
the parser stopped. A completion is drawn from the engine's
registry of commands, the one the session `quai` completes from,
and an item says what it is: a command, an accessor, a child, a
property or a trait. A model file is left alone: the diagnostics
are for queries.

The server speaks two protocols over one core:

```sh
quarb-lsp                    # LSP JSON-RPC on standard input and output
quarb-lsp --kaivrpc SOCKET   # kaivrpc on a Unix socket
```

Over JSON-RPC it is a standard language server for any editor.
Over kaivrpc its methods are `quarb-lsp/diagnostics` and
`quarb-lsp/complete`, and the socket is `/tmp/quarb-lsp.sock`
where the command names none.

## Where it is used

`cargo install quarb-lsp` builds the server. The crate is also a
library: its module `framing` holds the framing of both protocols,
and `quarb-code-lsp`, the server of the code level, is built on
it. In Rust the module is `quarb_lsp::framing`, on
[docs.rs](https://docs.rs/quarb-lsp).

More in the manual, under
[The engine and the tools](https://quarb.org/manual.html#the-engine-and-the-tools).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
