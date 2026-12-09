# quarb-full

The command line of [Quarb](https://quarb.org), one path language
over everything tree-shaped: files, JSON, databases, git history,
mail. This package is `qua` as a wheel, with every adapter, and no
Rust toolchain is needed to have it.

```sh
pip install quarb-full
```

## A first look

A query is a path, and a pipe after it works on what the path
found. The file here is a table of books,
<https://data.quarb.org/recipes/lib-books.csv>:

```text
$ qua '/row[::genre = "epic"]::title' lib-books.csv
The Iliad
The Odyssey
The Epic of Gilgamesh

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
repository: what changes is the source named after the query. Each
source takes a name where there are several, and one query relates
them.

## What the wheel is

It is the command and nothing else: the library to import is the
package `quarb`. `qua` is a console script over an extension
module, so it runs in the Python it is installed into, a virtual
environment, pipx, uv or conda alike, and `python -m quarb_full`
runs the same command. One wheel a platform serves every CPython
from 3.9 on: Linux (x86_64 and aarch64), macOS (Intel and Apple
silicon) and Windows (x86_64).

Both this package and `quarb` install a command named `qua`, and
the one installed last wins. Where both are wanted, install
`quarb-full` second.

## The Python command libraries

Five libraries of commands come with the wheel: `np:`, `pd:`,
`sp:`, `sklearn:` and `morph:`, over numpy, pandas, scipy,
scikit-learn and pymorphy3. They use the packages of the same
Python, which pip installs with the wheel:

```text
$ qua '/*::tip @| np:percentile(90)' tips.csv
5.0
```

The file is at <https://data.quarb.org/recipes/sci/tips.csv>.

## Where to read more

- `qua man NAME` prints the page of a command, of a diagnostic's
  code or of a glyph, from the command itself.
- The [manual](https://quarb.org/manual.html) reads the language
  through, and the [recipes](https://quarb.org/recipes.html) solve
  one task each.
- The [guides](https://quarb.org/guides.html) start from a tool
  you know: XPath, jq, SQL, pandas, CSS selectors, git.
- The [adapters](https://quarb.org/adapters.html) list every kind
  of source and how it is mounted.
- The [install page](https://quarb.org/install.html) has every
  other route and what each weighs.

## License

Dual-licensed under either of MIT or Apache-2.0, at your option.
