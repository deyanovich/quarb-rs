# quarb-model

The model files of [Quarb](https://quarb.org), one path language
over everything tree-shaped. A model file declares structure that
data implies and does not hold: the role of a row, a value as a
node of its own, a property that refers to a node. A query run
with the model reads it as if the data had declared it.

```text
$ cat catalogue.model
mount books=books.csv;
mount authors=authors.csv;
node /library/book: /books/*;
node /writers/author: /authors/*;
node /genres/genre: /books/*::genre @| unique;
ref /books/*::author --> /writers/author[::id = $];
ref /books/*::genre --> /genres/genre;

$ qua --model catalogue.model '//book[->author::language = "Greek"]::title'
The Iliad
The Odyssey
The Histories

$ qua --model catalogue.model '//genre
       | %(genre = ::; books = (<-book @| count))'
%(genre = "epic"; books = 3)
%(genre = "history"; books = 1)
%(genre = "poem"; books = 1)
%(genre = "tragedy"; books = 1)
%(genre = "comedy"; books = 3)
%(genre = "novel"; books = 4)
```

The model is at <https://data.quarb.org/guides/library/catalogue.model>,
with its two tables beside it.

`mount` opens a source under a name. `node` gives nodes a role and
a home, or makes nodes of the values a query answers. `ref`
declares that a property refers to a node, and the reference is
then a link, walked both ways. The other statements are `rel`,
`edge`, `alias`, `trait`, `property`, `index`, `graph`, `tree`,
`unit`, `units`, `weight-potential`, `use`, `def` and `macro`.
Nothing is copied: the nodes of the source stand unchanged, and
what the model derives is made when a query first reaches it.

## Where it is used

It is a part of the engine, built on `quarb` alone. `qua` and the
session `quai` load a model file with `--model`, and the Python
package and the builds for the browser read a model's statements
through it. `qua` is the command-line tool: `cargo install qua`.
In Rust a model is `quarb_model::Model`, and `ModelAdapter` lays
it over an adapter, on [docs.rs](https://docs.rs/quarb-model).

More on [model files](https://quarb.org/models.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
