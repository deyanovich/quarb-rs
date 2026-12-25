# quarb-oracle

The Oracle Database adapter of [Quarb](https://quarb.org), one
path language over everything tree-shaped. A schema is read as a
tree two levels deep: the tables of the connected user are the
children of the root, the rows are the children of a table, and a
column is a property of its row. A foreign key of one column is a
crosslink from row to row. The target is
`oracle://USER:PASS@HOST[:PORT]/SERVICE`.

A row is named by its primary key, so one row is a path of two
steps, `/table/KEY`, and `::column` reads a column of it. A foreign
key is followed by the arrow after its column, `::column-->`. No
join is written: the schema says how the tables meet.

Oracle stores a name created without quotes in capitals, a case
its author never chose. A name stored with no lowercase letter is
listed in lower case: the table `ALBUMS` is `albums` and its column
`TITLE` is `title`, so that one query reads a schema on every
database. A name stored with a lowercase letter was created in
quotes and is listed as it is stored. Where a schema holds a name
in capitals beside the same name in lower case, the one in lower
case keeps its spelling, the other is listed in capitals, and the
mount says so.

A `NUMBER` of scale zero arrives as an integer, `BINARY_FLOAT` and
`BINARY_DOUBLE` as floats, and the character types as text. A
`DATE` or a `TIMESTAMP` arrives written in ISO 8601, and a
`NUMBER` of any other scale as a text. Beside an instant or a
number, a text that writes one is read as it, in a comparison and
in arithmetic. A `BLOB` and a `RAW` are bytes. A `LONG`, a
`LONG RAW` and a `BFILE` read as null.

The driver is ODPI-C, which loads the Oracle client library when it
connects. The schema is read at the mount. A table is read whole
only when a query asks for all of it, and a step reads the rows it
lands on, by key. Where a whole query can be said in SQL, the server
answers it, and `--info` shows the statement. Such a statement
writes its names without quotes. A query over a name that only
quotes can write, a reserved word such as `comment`, a name with a
space, or a name stored in lower case, is answered by the engine,
and `--info` says why. The adapter sends queries, with one
exception: where a plan or a budget is asked for (`--plan`,
`--budget`), it asks the optimizer for an estimate with `EXPLAIN
PLAN`, a statement that fills Oracle's plan table.

## Options of the mount

In the URL's query string:

- `crosslinks=LABEL,LABEL` changes no result. It holds the foreign
  keys of the named labels in memory, at the price of one whole
  read of their tables, and a reverse step along one is then a
  lookup.

## Where it is used

`qua`, the command-line tool, mounts an `oracle://` target through
this crate: `cargo install qua`. In Rust the adapter is
`quarb_oracle::OracleAdapter`, on
[docs.rs](https://docs.rs/quarb-oracle). It is built on
`quarb-relational`, the model the relational adapters share.

More in [Quarb for SQL Users](https://quarb.org/guides/sql.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
