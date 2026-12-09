# quarb-pyvalue

The Python value mapping of [Quarb](https://quarb.org), one path
language over everything tree-shaped. It turns the values of a
query into Python objects and Python objects into values: null and
`None`, a number or a text as itself, a list and a `list`, a
record and a `dict`, an instant and a `datetime` with its zone, a
duration and a `timedelta`, a quantity and `quarb.Quantity`.

It is a part of the engine and no adapter. The Python package
hands its answers to Python with it. The `python:` mount and the
command libraries that wrap a Python package, `quarb-lib-numpy`,
`quarb-lib-pandas`, `quarb-lib-scipy`, `quarb-lib-sklearn` and
`quarb-lib-morph`, hand values in and take results out with it.
Its work shows where a query calls a function of a Python module:

```text
$ qua '/books/*::price @| py:total' store.json py=python:./helpers.py
68.99

$ qua '/books/* | %(::title; t = (::price | py:tag(--data=$_ --k="p")))' store.json py=python:./helpers.py
%(title = "The Histories"; t = %(p = 22.5))
%(title = "Don Quixote"; t = %(p = 9.99))
%(title = "Candide"; t = %(p = 7.5))
%(title = "The Divine Comedy"; t = %(p = 11.0))
%(title = "The Peloponnesian War"; t = %(p = 18.0))
```

The module is at <https://data.quarb.org/guides/helpers.py> and
the document at <https://data.quarb.org/guides/store.json>.

In the first query the prices reach `total(xs)` as one Python list.
In the second each price goes in as a float, and the `dict` that
`tag` returns comes back as a record. A tuple comes back as a
list, and a period goes in as its ISO text. An object that has no
mapping, a compiled pattern or a fitted estimator, stays a library
value: it is kept as it is and handed back whole to the next
command that takes it.

## Where it is used

`qua` is the command-line tool. The `python:` mount and the Python
libraries are features of its build:
`cargo install qua --features python-libs`. In Rust the two
directions are `value_to_py` and `py_to_value`, on
[docs.rs](https://docs.rs/quarb-pyvalue). The feature
`auto-initialize` starts the interpreter on first use, for a host
that embeds Python.

More in the manual, under
[A Python Module as an Environment](https://quarb.org/manual.html#a-python-module-as-an-environment).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
