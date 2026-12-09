# quarb-relational

The relational model of [Quarb](https://quarb.org), one path
language over everything tree-shaped. It is the reading the
database adapters share: the tables are the children of the root,
a row is named by its primary key, a column is a property of its
row, and a declared foreign key is a crosslink from row to row.

It is no adapter and mounts nothing by itself. A database adapter
is a driver for it: the driver connects, reads the catalog and
hands over rows, and this crate answers the queries. Built on it
are `quarb-sqlite`, `quarb-postgres`, `quarb-mysql`, `quarb-mssql`,
`quarb-oracle`, `quarb-duckdb`, `quarb-bigquery` and
`quarb-athena`, and the two spreadsheet adapters, `quarb-xlsx` and
`quarb-gsheet`. Its work shows in any query over a database:

```text
$ qua '/scrolls/* | %(::title; by = ::author-->::name)' library.db
%(title = "Iliad"; by = "Homer")
%(title = "Odyssey"; by = "Homer")
%(title = "Theogony"; by = "Hesiod")
%(title = "Works and Days"; by = "Hesiod")

$ qua '/authors/homer<-author | ::title' library.db
Iliad
Odyssey

$ qua '^/authors | %(:::loaded; :::n-loaded)' library.db
%(loaded = false; n-loaded = 0)
```

The file is at <https://data.quarb.org/adapters/library.db>.

A foreign key is followed by the arrow after its column,
`::author-->`, and as a link under its label, forwards with `->`
and backwards with `<-`. A key of several columns declares no
reference. The schema is read once, at the mount. A table is read
whole only when a query asks for all of it, and a step reads the
rows it lands on, by key. A table no query touches is never read,
which the last command shows: `:::loaded` says whether a table was
read whole, and `:::n-loaded` how many of its rows are in memory.

## Where it is used

`qua` is the command-line tool: `cargo install qua`. In Rust the
model is `quarb_relational::RelationalModel`, built from the
`TableSpec` of each table, and a driver hands its rows over
through a `Fetcher` and a `KeyFetcher`, on
[docs.rs](https://docs.rs/quarb-relational).

More in [Quarb for SQL Users](https://quarb.org/guides/sql.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
