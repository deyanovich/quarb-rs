# quarb-lib-numpy

The numpy command library of [Quarb](https://quarb.org), one path
language over everything tree-shaped. Every function of numpy and
every method of `ndarray` is a command under the prefix `np:`,
named as numpy names it: `np:mean`, `np:percentile(90)`,
`np:linalg.norm`. The stream after `@|` is the array.

```text
$ qua '/*::tip @| np:percentile(90)' tips.csv
5.0

$ qua '/*::tip @| np:round(1) | @[..5]' tips.csv
@(1.0; 1.7; 3.5; 3.3; 3.6)

$ qua '/*::tip @| np:meen' tips.csv
error REFUSED (query): refused: numpy and ndarray have no 'meen'; nearest: mean, median
```

The file is at <https://data.quarb.org/recipes/sci/tips.csv>.

The commands are reflected from the package. The signature of a
command is read from the function's own, and a parameter is given
as an operand, in the function's order, or by name as an option,
`np:std(--ddof=1)`, with underscores written as hyphens. A list of
numbers goes in as a vector, a list of lists as a matrix, and a
list of records as the matrix of its numeric fields. An array that
comes back is a table, which `| @` reads into a list, and a numpy
scalar comes back as a number. A name that reads or writes outside
the query is withheld.

## Where it is used

`qua`, the command-line tool, has the library when it is built
with the feature `numpy`: `cargo install qua --features numpy`.
The feature `python-libs` builds in all five Python libraries. The
build needs a Python with its development headers, and a run needs
the package: `pip install numpy`. Where the package is missing, a
query that names the library is refused with that line.
`pip install quarb-full` installs a `qua` that has the five
libraries. In Rust the library is `quarb_lib_numpy::Numpy`, on
[docs.rs](https://docs.rs/quarb-lib-numpy).

More in the manual, under
[Command Libraries](https://quarb.org/manual.html#ch:libraries).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
