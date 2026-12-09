# quarb-code

The code level of [Quarb](https://quarb.org), one path language
over everything tree-shaped. Source code is read as the program
its reader has in mind: a function, a type or a module is a node
named by its own identifier, so a path goes down through a program
by name, `/lexer/lex/is_name_char`.

```text
$ qua '//*<function>:name' code:calls.rs
lex
is_name_char
helper
f
run

$ qua '//helper<-definition' code:calls.rs
/run/call

$ qua '//*<function>[!<-definition]:name' code:calls.rs
lex
run
```

The file is at <https://data.quarb.org/recipes/calls.rs>.

The prefix `code:` before a file or a directory asks for this
reading. A declaration is named by its identifier, and every other
construct of the vocabulary by its keyword, `if`, `for`, `call`. A
function with no name of its own takes the name of the binding
that receives it, as the closure `f` does above. The traits say
what a node is: `<function>`, `<type>`, `<module>`, `<loop>`,
`<conditional>`, `<call>`, `<import>`. `::signature` is the head
of a declaration, `::doc` its documentation, `::callee` what a
call calls, and the bare `::` the source text. `:::start-line`,
`:::end-line` and `:::lang` say where a node stands and in which
language.

A call carries the edge `->definition` to the declaration of that
name in its file, and `<-definition` walks it back. The second
query asks who calls `helper`, and the third lists the functions
that nothing in the file calls. The languages are Rust, Python,
JavaScript and C, one vocabulary over the four.

## Where it is used

`qua`, the command-line tool, mounts a `code:` target through this
crate: `cargo install qua`. So do the session `quai` and the
Python package, and the language server `quarb-code-lsp` answers
an editor from it. It is built on `quarb-tree-sitter`, the syntax
level. In Rust the model is `quarb_code::CodeModel`, on
[docs.rs](https://docs.rs/quarb-code).

More in the manual, under
[Source Code as an Arbor](https://quarb.org/manual.html#sec:code-level).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
