# quarb-tree-sitter

The syntax-level adapter of [Quarb](https://quarb.org), one path
language over everything tree-shaped. A source file is read as the
syntax tree its tree-sitter grammar parses: a node is named by its
kind in the grammar, its value is its source text, and the fields
the grammar declares are its properties.

```text
$ qua '//function_item::name' calls.rs
lex
is_name_char
helper
run

$ qua '//function_item[::name = "helper"] | %(:::start-line; :::end-line)' calls.rs
%(start-line = 35; end-line = 41)

$ qua '//call_expression::function @| unique' calls.rs
c.is_alphanumeric
Vec::new
input.chars
is_name_char
out.push
f
lx.helper
```

The file is at <https://data.quarb.org/recipes/calls.rs>.

A source file mounts this way by its extension, with no prefix:
`.rs` for Rust, `.py` for Python, `.js`, `.mjs`, `.cjs` and `.jsx`
for JavaScript, `.c` and `.h` for C. The named nodes of the
grammar are the nodes of the tree, and punctuation and keywords
are left out. `:::kind` is a node's kind, `:::field` the field it
fills in its parent, and `:::start-line` and `:::end-line` its
lines, counted from one. In a directory mounted with `--graft` every
source file opens where it stands, so one query reads the syntax
of a whole tree of files.

The names here are the grammar's own, and they differ from one
language to the next: a function is a `function_item` in Rust and
a `function_definition` in Python. The code level, the prefix
`code:`, reads the same parse under one vocabulary, through the
crate `quarb-code`.

## Where it is used

`qua`, the command-line tool, mounts a source file through this
crate: `cargo install qua`. With `--cache` a parsed tree is kept
on the disk, by the content of its file, and the next query loads
it. In Rust the adapter is
`quarb_tree_sitter::TreeSitterAdapter`, on
[docs.rs](https://docs.rs/quarb-tree-sitter).

More in the manual, under
[Source Code as an Arbor](https://quarb.org/manual.html#sec:code-level).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
