# quarb-code-lsp

The language server of the code level of
[Quarb](https://quarb.org), one path language over everything
tree-shaped. It answers an editor's questions about source code:
the outline of a file, the definition of a name, its references,
the hover text and the symbols of a workspace. Every answer is a
query of the code level, run when it is asked, and the server
keeps no index.

It is a reading tool. Rename, completion and diagnostics while
typing are the work of a language's own server, and this one
stands beside that server and does not replace it. It reads Rust,
Python, JavaScript and C.

The server speaks two protocols over one core:

```sh
quarb-code-lsp                    # LSP JSON-RPC on standard input and output
quarb-code-lsp --kaivrpc SOCKET   # kaivrpc on a Unix socket
```

Over JSON-RPC it is a standard language server for any editor.
Over kaivrpc its methods are `quarb-code-lsp/symbols`,
`quarb-code-lsp/definition`, `quarb-code-lsp/references`,
`quarb-code-lsp/hover` and `quarb-code-lsp/query`, one request a
connection. The last runs any query of the code level and answers
its rows, and JSON-RPC has the same method under the name
`quarb/query`. A definition and a reference are found by the
declared name, and where several declarations bear one name every
one of them is answered. The hover text is a declaration's
`::signature` and its `::doc`. Parsed files are kept in the cache
of the syntax level, so a second question over a workspace is
answered faster than the first.

## Where it is used

`cargo install quarb-code-lsp` builds the server. The editor
extensions for Vim and for VS Code start it and speak kaivrpc to
it. It is built on `quarb-code`, the code level, and on
`quarb-lsp` for the framing of both protocols.

More in the article
[The IDE that isn't running](https://quarb.org/articles/the-ide-that-isnt-running.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
