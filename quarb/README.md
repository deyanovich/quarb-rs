# quarb

The engine of [Quarb](https://quarb.org), one path language over
everything tree-shaped: files, JSON, databases, git history, mail.

Quarb queries arbors. An arbor is a tree of nodes carrying
properties, threaded with crosslinks: a directory with its symlinks,
an HTML page with its hyperlinks, a database with its foreign
keys. This crate parses a query and evaluates it against an
adapter, which maps one kind of source onto the arbor model.

To run queries from a shell, install the command line instead:
`cargo install qua`.

## A whole program

```sh
cargo add quarb quarb-json
```

The program parses a document, runs one query and prints the
values:

```rust
use quarb::QueryResult;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let shelf = r#"{"books": [
        {"title": "Don Quixote", "year": 1605},
        {"title": "Candide", "year": 1759},
        {"title": "Faust", "year": 1808},
        {"title": "Anna Karenina", "year": 1877}
    ]}"#;
    let doc = quarb_json::JsonAdapter::parse(shelf)?;
    match quarb::run("/books/*[::year > 1800]::title", &doc)? {
        QueryResult::Values(values) => {
            for value in values {
                println!("{}", value.display_form());
            }
        }
        QueryResult::Nodes(nodes) => println!("{} nodes", nodes.len()),
    }
    Ok(())
}
```

It prints `Faust` and `Anna Karenina`.

## Adapters

Each kind of source is a crate of its own, so a binary carries
the adapters it mounts and no others: `quarb-json`, `quarb-csv`,
`quarb-fs`, `quarb-git`, `quarb-postgres`, and many more. The
[catalog](https://quarb.org/adapters.html) names them all.

An adapter is one trait, `ArborAdapter`. Implement it for your own
data model and the whole language runs over it. Three methods are
required, `root`, `children` and `name`, and the rest have
defaults: properties, traits, links, the bounds of a walk. The
trait is documented on [docs.rs](https://docs.rs/quarb).

A program that is not written in Rust presents its data without
these crates, over the
[serve protocol](https://quarb.org/guides/serve.html).

## Features

On by default:

- `colligo`: collation by locale. Off, `sort(LOCALE)` still parses
  and orders by the standard comparison, and about 1 MB of
  collation data is saved.
- `decode-formats`: the structured readings of `decode` (YAML,
  TOML, XML, JSON). Off, `decode` keeps the byte schemes.
- `kaiv`: the commands `| kaiv` and `@| kaiv`, which render values
  as a kaiv document.
- `desm`: the sentence bonds of a `.desm` file. Off, `sentences`
  segments by UAX #29 alone.

Off by default:

- `cjk`: the CJK encodings at the source boundary (`gbk`,
  `shift_jis`, `euc-kr`, `big5`), whose tables are the bulk of the
  encoding library. `qua` turns it on.
- `debug-diagnostics`: the evaluation's own notes, for whoever
  works on the engine.

## Documentation

- The [specification](https://quarb.org/spec/latest) is the
  authority on what a query means.
- The [manual](https://quarb.org/manual.html) reads the language
  through, and the
  [Language Reference](https://quarb.org/reference.html) has an
  entry for each construct.
- The [recipes](https://quarb.org/recipes.html) solve one task
  each, with the data they run on.

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
