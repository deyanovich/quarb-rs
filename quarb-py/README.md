# quarb

The Python package of [Quarb](https://quarb.org), one path language
over everything tree-shaped. `import quarb` loads a source once and
asks it any number of queries, and the answers come back as Python
values.

```sh
pip install quarb
```

```python
>>> import quarb
>>> shelf = quarb.loads("""{"books": [
...   {"title": "Don Quixote", "year": 1605, "pages": 863},
...   {"title": "Candide", "year": 1759, "pages": 129},
...   {"title": "Anna Karenina", "year": 1877, "pages": 864}
... ]}""", "json")
>>> shelf.values('/books/*[::year > 1700]::title')
['Candide', 'Anna Karenina']
>>> shelf.value('/books/*::pages @| sum')
1856
>>> shelf.records('/books/*[::year < 1700] | %(::title; ::year)')
[{'title': 'Don Quixote', 'year': 1605}]
>>> shelf.nodes('/books/*[::pages > 800]')
['/books/1', '/books/3']
```

A query is a path, and a pipe after it works on what the path
found. The same query text runs at the command line and in the
browser.

## Sources

`quarb.loads(text, "json")` reads a text in the notation it names,
and `quarb.load(path)` a file of JSON, YAML, TOML, CSV, XML, HTML
or Markdown. `quarb.open(target)` opens any source this package
reads: those files, a SQLite database, a spreadsheet, an archive, a
directory, a repository (`git:PATH`) and source code.
`quarb.mount(["shelf.json", "library.db"])` puts several sources
under one root, each under its name, so one query relates them.
The stores that are reached over a network belong to the command
line of the package `quarb-full`.

## Answers

`values` answers whatever a query yields, each result as a Python
value: a number as an `int` or a `float`, a text as a `str`, null
as `None`, a record as a `dict`, a list as a `list`, and a node as
its locator, a `str`.

The other three readers answer the same and check a promise.
`records` is for a query that yields records and raises
`TypeError` where a result is a node or a scalar. `nodes` is for a
query that ends on nodes and raises `TypeError` where it projected
values. `value` is for a query that yields one value: it answers
that value, `None` where there is none, and raises `ValueError`
where there are more. Nothing is converted on the way: a node
becomes a record where the query says so, with `| %`.

```python
>>> shelf.values('/books/*[::year < 1700]')
['/books/1']
>>> shelf.records('/books/*[::year < 1700] | %')
[{'title': 'Don Quixote', 'year': 1605, 'pages': 863}]
```

An instant is a `datetime` with its zone, a duration a
`timedelta`, and a quantity keeps its unit:

```python
>>> shelf.value('= 1900-01-01 + 12d')
datetime.datetime(1900, 1, 13, 0, 0, tzinfo=datetime.timezone.utc)
>>> shelf.value('= 5km + 300m')
Quantity(magnitude=5300, unit="m", written="5.3 km")
```

A query the engine refuses raises `ValueError` with the engine's
own sentence. What a run warned of is data:

```python
>>> shelf.values('/books/*::isbn')
[None, None, None]
>>> shelf.diagnostics()
[('warning', 'UNKNOWN_PROPERTY', '::isbn', "none of the 3 nodes read has the property 'isbn'; their properties: title, year, pages")]
```

`quarb.run(query, text, notation)` answers the lines the command
line prints, `quarb.translate(source, "jq")` turns a jq filter, an
XPath expression or a SQL statement into a query, and
`quarb.man("count")` is a command's page.

## The command

The package installs a small `qua` that runs one query over one
source of those above. The whole command line, with every option
and every adapter, is the package `quarb-full`. Both install a
command of that name and the one installed last wins, so install
`quarb-full` second where both are wanted.

## Jupyter

```sh
pip install "quarb[jupyter]"
python -m quarb.kernel install
```

In the kernel every cell is a query over what the session has
mounted, and a cell that holds `mount org.json` mounts. In an
IPython notebook `%load_ext quarb.ipython` brings the same in as
magics: `%quarb` takes its line as a query, and `%%quarb` the
whole cell. JupyterLab's highlighting of Quarb is in the wheel.

More in [The Quarb Jupyter Guide](https://quarb.org/guides/jupyter.html)
and on the [install page](https://quarb.org/install.html).

## License

Dual-licensed under either of MIT or Apache-2.0, at your option.
Both texts are in the package.
