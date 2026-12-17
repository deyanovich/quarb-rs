# quarb-serve

The serve protocol of [Quarb](https://quarb.org), one path
language over everything tree-shaped. Any program can be a source:
`qua` starts it as a child process and asks it for its tree, a
question a line on its standard input and an answer a line on its
standard output, in JSON. The program links nothing of Quarb and
may be written in any language.

```text
$ qua '/books/*::title' 'serve:python3 shelf.py'
Don Quixote
Candide
Faust
Anna Karenina

$ qua '/books/*[::year > 1800] | %(::title; ->by::name)' 'serve:python3 shelf.py'
%(title = "Faust"; name = "Johann Wolfgang von Goethe")
%(title = "Anna Karenina"; name = "Leo Tolstoy")

$ qua '/authors/goethe<-by::title' 'serve:python3 shelf.py'
Faust
```

The program is at <https://data.quarb.org/guides/shelf.py>, eighty
lines of Python with no library beyond the standard one.

The target is `serve:` before a command line. The questions are
the ones an adapter answers: the root, the children of a node, its
parent, its name, its traits, a property, its links. A node is a
number that the program chooses and `qua` hands back. The first
exchange is a greeting, `hello`, in which the program gives its
name and the number of the protocol it speaks. An answer is kept
for each node, so a walk does not ask twice, and a served source
mounts beside any other: a correlation may relate it to a file or
a database.

A program that fails the greeting is refused at the mount. One
that stops answering after it, its stream closed or a line that is
no message, is told by a warning, `SERVE_UNANSWERED`: a question
left unanswered takes what its kind answers by default (no
children, no name, no property), so the answer may be short.

## Where it is used

`qua`, the command-line tool, mounts a `serve:` target through
this crate: `cargo install qua`. A program in Rust needs no
protocol code: it implements the adapter trait of `quarb` over its
own data and hands it to `quarb_serve::serve`. The other side is
`quarb_serve::ServeAdapter`, which starts the command and stands
for it as an adapter, on [docs.rs](https://docs.rs/quarb-serve).

More in [The Quarb Serve Protocol Guide](https://quarb.org/guides/serve.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
