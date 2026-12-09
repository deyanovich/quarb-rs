# qua

The command line of [Quarb](https://quarb.org), one path language
over everything tree-shaped: files, JSON, databases, git history,
mail. Each on its own, or several in a single query.

```text
$ qua '/row[::genre = "epic"]::title' lib-books.csv
The Iliad
The Odyssey
The Epic of Gilgamesh
```

## Install

```sh
cargo install qua
```

`pip install quarb-full` installs the same command line as a
wheel, with the Python command libraries. The
[install page](https://quarb.org/install.html) has every route
and what each weighs.

## A first look

A query is a path, and a pipe after it works on what the path
found. The file here is a table of books,
<https://data.quarb.org/recipes/lib-books.csv>:

```text
$ qua '/row[::year < 1700] | %(::title; ::year)' lib-books.csv
%(title = "La divina commedia"; year = "1320")
%(title = "Hamlet"; year = "1603")
%(title = "The Tempest"; year = "1611")
%(title = "Tartuffe"; year = "1664")
%(title = "Le Misanthrope"; year = "1666")

$ qua '/row @|{.::genre} %($.genre; n = count)' lib-books.csv
%(genre = "epic"; n = 3)
%(genre = "history"; n = 1)
%(genre = "poem"; n = 1)
%(genre = "tragedy"; n = 1)
%(genre = "comedy"; n = 3)
%(genre = "novel"; n = 4)
```

The same path reads a JSON document, a directory, a database or a
repository: what changes is the source named after the query.

## Several sources in one query

Each source takes a name, and a path starts at it. Books and
their authors, from two files
(<https://data.quarb.org/recipes/lib-authors.csv> is the second):

```text
$ qua '/books/*[::genre = "comedy"]
       <=> /authors/*[::id = $$0::author]
       | %(::title; author = $$1::name)' \
      books=lib-books.csv authors=lib-authors.csv
%(title = "The Tempest"; author = "William Shakespeare")
%(title = "Tartuffe"; author = "Molière")
%(title = "Le Misanthrope"; author = "Molière")
```

The two sources need not be of one kind: a table with a JSON
file, a repository with a log.

## Output for other programs

`--json`, `--jsonl` and `--csv` print the same answer for a
program, and `--pretty` as a table for a reader:

```text
$ qua --pretty '/row[::year < 1700] | %(::title; ::year)' lib-books.csv
title               year
------------------  ----
La divina commedia  1320
Hamlet              1603
The Tempest         1611
Tartuffe            1664
Le Misanthrope      1666
```

## Where to read more

- `qua man NAME` prints the page of a command, of a diagnostic's
  code or of a glyph, from the binary itself.
- The [manual](https://quarb.org/manual.html) reads the language
  through, and the [recipes](https://quarb.org/recipes.html) solve
  one task each.
- The [guides](https://quarb.org/guides.html) start from a tool
  you know: XPath, jq, SQL, pandas, CSS selectors, git.
- The [adapters](https://quarb.org/adapters.html) list every kind
  of source and how it is mounted.
- The [playground](https://demo.quarb.org) runs queries in the
  browser, with nothing to install.

## Features

The default build carries the full fleet of adapters and the
translators from XPath, jq and SQL (`--xpath`, `--jq`, `--sql`),
which take the query you already have. Two things are opt-in:

- `--features kuzu` adds the embedded graph database Kùzu, which
  bundles a large C++ build. Its build notes: with GCC 15 it needs
  `CXXFLAGS="-include cstdint"`, and since Kùzu and DuckDB both
  bundle mbedtls, linking the two into one binary needs a linker
  flag, so the line is

  ```sh
  RUSTFLAGS="-C link-arg=-Wl,-z,muldefs" cargo install qua --features kuzu
  ```

- `--features python-libs` builds in the five Python command
  libraries (`np:`, `pd:`, `sp:`, `sklearn:`, `morph:`) and the
  `python:` mount, which makes the functions of a module of your
  own into commands (`py=python:./helpers.py`). They need a Python
  with its development headers at build time, and the packages
  they wrap come from pip. The manual's chapter
  [Command Libraries](https://quarb.org/manual.html#ch:libraries)
  says what each adds.

Two more binaries stand beside this one: `cargo install quai` is
the interactive session, and `cargo install quarb-calc` is `qc`,
the calculator.

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
