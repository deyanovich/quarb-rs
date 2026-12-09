# Quarb

The engine of [Quarb](https://quarb.org), one path language over
everything tree-shaped: files, JSON, databases, git history, mail.
A path walks each of them the same way, and one query may cross
from one into another. This repository is the implementation in
Rust: the engine, the tools built on it, and an adapter for every
kind of source.

```text
$ qua '/row[::genre = "epic"]::title' lib-books.csv
The Iliad
The Odyssey
The Epic of Gilgamesh

$ qua '/row @|{.::genre} %($.genre; n = count)' lib-books.csv
%(genre = "epic"; n = 3)
%(genre = "history"; n = 1)
%(genre = "poem"; n = 1)
%(genre = "tragedy"; n = 1)
%(genre = "comedy"; n = 3)
%(genre = "novel"; n = 4)
```

The file is at <https://data.quarb.org/recipes/lib-books.csv>.

## Install

```sh
cargo install qua        # the command line, built from this tree
pip install quarb-full   # the same command line as a wheel
```

The [install page](https://quarb.org/install.html) has every route
and what each weighs.

## The crates

Every crate named here is a directory with a README of its own.

- The engine: `quarb`.
- The tools: `qua`, the command line. `quai`, the interactive
  session. `quarb-calc`, the calculator `qc`. Two language
  servers, `quarb-lsp` for queries and `quarb-code-lsp` for source
  code.
- File formats: `quarb-json`, `quarb-yaml`, `quarb-toml`,
  `quarb-csv`, `quarb-xml`, `quarb-html`, `quarb-markdown`,
  `quarb-cbor`, `quarb-xlsx`, `quarb-gsheet`, `quarb-pdf`,
  `quarb-lines`, `quarb-kaiv`, `quarb-atrep` and `quarb-archive`,
  and `quarb-fs` for a directory.
- Documents as a reader sees them: `quarb-text`, with
  `quarb-text-markdown`, `quarb-text-html`, `quarb-text-latex`,
  `quarb-text-docx`, `quarb-text-odt`, `quarb-text-rtf`,
  `quarb-text-doc`, `quarb-text-epub`, `quarb-text-pdf`,
  `quarb-text-djvu`, `quarb-text-ofd`, `quarb-text-hwpx`,
  `quarb-text-uof` and `quarb-text-koine`, and `quarb-web` for a
  whole site.
- Databases: `quarb-sqlite`, `quarb-postgres`, `quarb-mysql`,
  `quarb-mssql`, `quarb-oracle`, `quarb-duckdb`, `quarb-bigquery`
  and `quarb-athena`, on `quarb-relational`.
- Graph stores: `quarb-neo4j`, `quarb-memgraph`, `quarb-falkordb`,
  `quarb-age`, `quarb-neptune`, `quarb-kuzu`, `quarb-arangodb` and
  `quarb-sparql`, with `quarb-cypher`.
- Document and key stores: `quarb-mongodb`, `quarb-cosmos`,
  `quarb-dynamodb`, `quarb-firestore`, `quarb-firebase`,
  `quarb-datastore`, `quarb-redis`, `quarb-ldap` and
  `quarb-metatheca`.
- Services: `quarb-kafka`, `quarb-kubernetes`, `quarb-github`,
  `quarb-gitlab` and `quarb-objstore`, and the logs of five
  clouds, `quarb-gcplogs`, `quarb-cwlogs`, `quarb-azlogs`,
  `quarb-cflogs` and `quarb-ddlogs`, on `quarb-logs`, `quarb-aws`
  and `quarb-http`.
- Repositories and mail: `quarb-git`, `quarb-maildir` and
  `quarb-imap`.
- Source code: `quarb-tree-sitter`, the syntax level, and
  `quarb-code`, the code level.
- Bridges from XPath, jq and SQL: `quarb-xpath`, `quarb-jq` and
  `quarb-sql`.
- Command libraries: `quarb-lib-graph`, and over Python packages
  `quarb-lib-numpy`, `quarb-lib-pandas`, `quarb-lib-scipy`,
  `quarb-lib-sklearn` and `quarb-lib-morph`, with `quarb-pyvalue`.
- Parts the others are built on: `quarb-open`, `quarb-mount`,
  `quarb-compose`, `quarb-model`, `quarb-session`, `quarb-serve`,
  `quarb-time` and `quarb-trace`.
- Beside the crates: `qm`, the inbox tool for the terminal.
  `quarb-py`, `quai-py` and `quarb-full-py`, the packages for
  Python. `quarb-wasm` and `quai-wasm`, the builds for the browser.

How each source is named in a command is in
[Quarb Adapters](https://quarb.org/adapters.html).

## Reading on

- [The manual](https://quarb.org/manual.html), from a first path to
  the whole language.
- [The guides](https://quarb.org/guides.html), for a reader who
  comes from jq, SQL, XPath, pandas or Cypher.
- [The recipes](https://quarb.org/recipes.html), one task each.
- [The specifications](https://quarb.org/spec.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
