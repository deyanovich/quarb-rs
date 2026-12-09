# quarb-lib-pandas

The pandas command library of [Quarb](https://quarb.org), one path
language over everything tree-shaped. Every function of pandas and
every method of `DataFrame` and `Series` is a command under the
prefix `pd:`, named as pandas names it. A stream of records after
`@|` is the frame, so a method is written as if the frame were
already there.

```text
$ qua '/* | %(::sex; bill = ::total_bill; ::tip)
       @| pd:groupby.mean(sex) | pd:round(2)' tips.csv
#(@(sex; bill; tip);
  %("Female"; 18.06; 2.83);
  %("Male"; 20.74; 3.09))

$ qua '/* | %(::sex; bill = ::total_bill; ::tip)
       @| pd:groupby.mean(sex) | pd:round(2) | %' tips.csv
%(bill = %(Female = 18.06; Male = 20.74); tip = %(Female = 2.83; Male = 3.09))
```

The file is at <https://data.quarb.org/recipes/sci/tips.csv>.

A frame that comes back is a table, printed as the table literal
with the frame's index as its first column. `| @` reads it by its
rows, one record a row, and `| %` by its columns. The objects
pandas builds on the way, such as a `groupby`, take their method
on the path: `pd:groupby.mean(sex)`. The commands are reflected
from the package: the signature is read from the method's own, and
a parameter is given as an operand or, by name, as an option, with
underscores written as hyphens. A name that reads or writes
outside the query is withheld, `pd:to_csv` among them.

## Where it is used

`qua`, the command-line tool, has the library when it is built
with the feature `pandas`: `cargo install qua --features pandas`.
The feature `python-libs` builds in all five Python libraries. The
build needs a Python with its development headers, and a run needs
the package: `pip install pandas`. Where the package is missing, a
query that names the library is refused with that line.
`pip install quarb-full` installs a `qua` that has the five
libraries. In Rust the library is `quarb_lib_pandas::Pandas`, on
[docs.rs](https://docs.rs/quarb-lib-pandas).

More in the manual, under
[Command Libraries](https://quarb.org/manual.html#ch:libraries).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
