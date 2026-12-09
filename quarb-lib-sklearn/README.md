# quarb-lib-sklearn

The scikit-learn command library of [Quarb](https://quarb.org), one
path language over everything tree-shaped. It adds five commands
under the prefix `sklearn:`, over the stream after `@|`: `pca`,
`kmeans`, `silhouette`, `tfidf` and `nmf`, a topic model. Every
other estimator of scikit-learn is a command by its dotted path,
as `sklearn:cluster.KMeans.fit_predict` is.

```text
$ qua '/row[::body_mass]
       | %(::species; ::bill_length; ::bill_depth;
           ::flipper_length; ::body_mass)
       @| sklearn:pca(-n=2 --digits=3)
       @| first(3)' 'sci/penguins.csv?autounits&null=NA'
%(label = "Adelie"; pc1 = -0.452; pc2 = -0.0133)
%(label = "Adelie"; pc1 = -0.402; pc2 = -0.00915)
%(label = "Adelie"; pc1 = -0.952; pc2 = 0.00826)

$ qua '/row[::body_mass]
       | %(::species; ::bill_length; ::bill_depth;
           ::flipper_length; ::body_mass)
       @| sklearn:silhouette(-k=3 --scale --random-state=0
           --digits=3)' 'sci/penguins.csv?autounits&null=NA'
0.447
```

The file is at <https://data.quarb.org/recipes/sci/penguins.csv>.

A stream of records is a table: the fields that read as numbers
are its columns, and the first text field is the row's label,
which comes back on every row of the result. The text commands
read a record's `text` field as the document. The options bear
scikit-learn's names, `--n-components`, `--random-state`, so its
documentation is the documentation of the commands. Where a record
has a null in a column, the command refuses and names the row,
which is why the path above keeps the birds that were weighed.

## Where it is used

`qua`, the command-line tool, has the library when it is built
with the feature `sklearn`: `cargo install qua --features sklearn`.
The feature `python-libs` builds in all five Python libraries. The
build needs a Python with its development headers, and a run needs
the package: `pip install scikit-learn`. `pip install quarb-full`
installs a `qua` that has the five libraries. In Rust the library
is `quarb_lib_sklearn::Sklearn`, on
[docs.rs](https://docs.rs/quarb-lib-sklearn).

More in the recipe
[Clusters, components and topics](https://quarb.org/recipes/clusters-components-and-topics.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
