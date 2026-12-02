# quarb

Python bindings for the [Quarb][quarb] query engine — `import
quarb`, plus `qua`, its command-line face. Quarb reads
structured text as an *arbor* — a tree-spanned graph — and runs
one query language over all of it, generalizing what XPath does
for XML and jq does for JSON to JSON, YAML, TOML, CSV/TSV, XML,
HTML, and Markdown alike. Try it live in the
[playground][playground].

[quarb]: https://quarb.org/
[playground]: https://demo.quarb.org/

## Install

```bash
pip install quarb
```

This installs the `quarb` Python module and the `qua` command
(the language is Quarb; `qua` is its CLI).

Wheels are published for Linux (x86_64, aarch64), macOS (arm64,
x86_64), and Windows (x86_64). The extension is built against
PyO3's stable ABI (`abi3-py38`); a single wheel covers CPython
3.8 and later.

## The `qua` command

The entry point covers what the bindings cover — one query over
a text document:

```bash
qua '/books/*[/price:: > 20]/title::' store.json
echo '{"users":[{"name":"ada"}]}' | qua -f json '/users/*/name::'
```

Beyond text, `quarb.open(path)` dispatches on kind over the full
local fleet — SQLite, kaiv (typed units), the filesystem
(`descend=True` grafts parseable leaves), git (`git:PATH`),
archives, XLSX, and source code — and `quarb.mount([a, b, ...])`
mounts several sources under one root so a single query joins
across them (a YAML file `<=>` a SQLite database). The networked
adapters — Postgres, MySQL, BigQuery, Neo4j, object stores,
mail — and DuckDB live in the Rust binary: `cargo install qua`.

## Quick start

```python
import quarb

doc = quarb.loads("""{
  "books": [
    {"title": "The Odyssey", "price": 25},
    {"title": "The Iliad",  "price": 18}
  ]
}""", "json")

doc.values('/books/*[/price:: > 20]/title::')
# ['The Odyssey']

doc.value('/books/*/price:: @| mean')
# 21.5

doc.records('/books/* | %(t = /title::; p = /price::)')
# [{'t': 'The Odyssey', 'p': 25}, {'t': 'The Iliad', 'p': 18}]

doc.plan('/books/*')                 # the static plan, as kaiv
doc.values('/books/*/title::', budget='nodes=1')
# ValueError: refused: the plan estimates 2 nodes; the budget allows 1
```

`loads(text, format)` / `load(path)` parse once into a
`Document`, queried many times. Results come back **typed**:
ints, floats, strings, `None` for null, tz-aware `datetime` for
instants, `timedelta` for durations, `Quantity` for unit-carrying
values, dicts for records. Formats: `json`, `yaml`, `toml`,
`csv`, `tsv`, `xml`, `html`, `markdown`.

The lower-level `quarb.run(query, text, format)` and
`quarb.run_file(query, path)` return the result *lines as
strings* — exactly what the `qua` CLI prints. All errors raise
`ValueError` with the engine's message.

For the query language itself — steps, criteria, readings,
patterns, joins — see the [user guide and spec][quarb].

## License

Licensed under either of Apache License, Version 2.0 or the MIT
license at your option. Both texts are bundled in the package.

## Jupyter

```
%load_ext quarb.ipython
%quarb_mount fleet.json
%quarb /hosts/*[::power<_kW> > 200_W]::name
```

The line of `%quarb` reaches the engine as written: IPython's own
`$name` and `{expr}` are not filled into it, so a query keeps its
`$_`, its `$$0` and its `{2}`. A query that ran is kept under the
number of its cell: `&7` is the query of `In [7]`, `&_` the last
query that ran, `&-2` the one before it.

The notebook's Python is in reach of a query, from the load of the
extension:

```
least = 100
def shout(s, mark="!"):
    return s.upper() + mark

%quarb /hosts/*[::disk > $,least]::name | py:shout
```

A variable is read as `$,name` wherever the session holds no value
pushed under that name (a pushed name wins): a number, a text, a
list, a `dict` as a record, a `datetime` as an instant, a
`timedelta` as a duration, a `DataFrame` as a table. The answer of
an earlier `%quarb` cell is `$,_5` (IPython's name for `Out[5]`;
`$,_` is the last one). A function is a command under `py:`: the
thread's value is its first parameter, operands are the parameters
after it, options the keywords (`| py:shout(--mark="?")`), and
`@| py:total` calls it once over the whole stream. A function, a
class and a module are no values: `$,shout` is refused toward
`| py:shout`.

`%%quarb [NAME]` runs a cell-sized query against a named mount.
A result closing in `@| pretty` renders as an HTML table (a table
value as its grid on its own; a record stream without it prints
its records); every result iterates as typed values (quantities
keep magnitude + unit) and converts with `.df` /
`.df_magnitudes()`. A query closing in a drawing renders rich
too: `@| tree` as a folding outline (every node with children
opens and closes, with *expand all* / *collapse all* on top),
`@| histogram` as a bar grid — the text the terminal prints
stays the plain form (`Document.values_html` answers both,
`quarb.closes_with_drawing` says when a query has a drawing).

For a notebook where *every* cell is a query, install the
dedicated kernel and pick **Quarb** in the launcher:

```
python -m quarb.kernel install
python -m quarb.kernel demo      # writes quarb-demo.ipynb to try
```

Cells are queries; `%mount`, `%connect`, `%use`, `%docs`,
`%translate`, and `%python` (an escape hatch — the rest of the
cell is Python, with the live `session` and the last result `_`
in scope) are the directives. Tab-completion offers the mounted
arbor's real child names, and the bundled JupyterLab extension
highlights Quarb syntax in cells automatically.
`%connect NAME PATH...` (magic:
`%quarb_connect`) attaches to a `qua --resident` daemon — for
arbors too large to rebuild per notebook, queried from a
standing session. `pip install quarb[jupyter]` pulls IPython,
pandas, and the kernel runtime.
