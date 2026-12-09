# quarb-lib-scipy

The scipy command library of [Quarb](https://quarb.org), one path
language over everything tree-shaped. It adds commands under the
prefix `sp:`: significance tests, correlations with their
p-values, a regression line and hierarchical clustering, over the
stream after `@|`. Every other function of scipy is a command by
its dotted path.

```text
$ qua '/* | %(::smoker; ::tip) @| sp:ttest(--digits=3)' tips.csv
%(statistic = -0.0922; pvalue = 0.927; df = 242.0)

$ qua '/* | %(bill = ::total_bill; ::tip)
       @| sp:linregress(--digits=3)' tips.csv
%(slope = 0.105; intercept = 0.92; rvalue = 0.676; pvalue = 6.69e-34; stderr = 0.00736)

$ qua '/*::tip @| sp:stats.skew' tips.csv
1.4564266884221506
```

The file is at <https://data.quarb.org/recipes/sci/tips.csv>.

A stream of numbers is a sample. A stream of records is a table:
the fields that read as numbers are its columns, and the first
text field is the row's label. A two-sample test splits the rows
into one sample per label, as `sp:ttest` does above for the
smokers and the rest. The results bear scipy's own names, so
scipy's documentation is the documentation of the commands. A
declared command that answers floats takes `--digits=N` and rounds
them to N significant digits. Where a row holds a value with no
numeric reading, the command refuses and names the row. The tests
take `--nan-policy=omit`, which skips a null.

## Where it is used

`qua`, the command-line tool, has the library when it is built
with the feature `scipy`: `cargo install qua --features scipy`.
The feature `python-libs` builds in all five Python libraries. The
build needs a Python with its development headers, and a run needs
the package: `pip install scipy`. Where the package is missing, a
query that names the library is refused with that line.
`pip install quarb-full` installs a `qua` that has the five
libraries. In Rust the library is `quarb_lib_scipy::Scipy`, on
[docs.rs](https://docs.rs/quarb-lib-scipy).

More in the manual, under
[Command Libraries](https://quarb.org/manual.html#ch:libraries).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
