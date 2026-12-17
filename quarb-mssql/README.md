# quarb-mssql

The Microsoft SQL Server adapter of [Quarb](https://quarb.org),
one path language over everything tree-shaped. A database is read
as a tree two levels deep: the tables of one schema are the
children of the root, the rows are the children of a table, and a
column is a property of its row. The schema is `dbo` unless the
mount names another. A foreign key of one column is a crosslink
from row to row. The target is
`mssql://USER:PASS@HOST[:PORT]/DATABASE`.

A row is named by its primary key, so one row is a path of two
steps, `/TABLE/KEY`, and `::COLUMN` reads a column of it. A
foreign key is followed by the arrow after its column,
`::COLUMN-->`, and as a link under its label, the column's name
without a final `_id`. No join is written for either: the schema
says how the tables meet.

A `bit` arrives as a boolean, an integer, a `real` or a `float` as
a number, the character types as text, and a `binary`, a
`varbinary` or an `image` as bytes. A value of any other type (a
decimal, a date, a uniqueidentifier, an xml) arrives as a text.
Beside a number or an instant, a text that writes one is
read as it, in a comparison and in arithmetic.

The port is 1433 where the target names none, and the server's TLS
certificate is trusted as it is presented. The schema is read at
the mount. A table is read whole only when a query asks for all of
it, and a step reads the rows it lands on, by key. Where a whole
query can be said in SQL, the server answers it, and `--info`
shows the statement. The adapter is read-only: every statement it
sends is a `SELECT`.

## Options of the mount

In the URL's query string:

- `crosslinks=LABEL,LABEL` changes no answer. It holds the foreign
  keys of the named labels in memory, at the price of one whole
  read of their tables, and a reverse step along one is then a
  lookup.
- `schema=NAME` reads the tables of that schema in place of `dbo`.
  A schema with no table in the database is refused, with the ones
  that have. Under another schema than `dbo` the server answers no
  whole query: the adapter reads the rows and the engine answers.

## Where it is used

`qua`, the command-line tool, mounts a `mssql://` target through
this crate: `cargo install qua`. In Rust the adapter is
`quarb_mssql::MssqlAdapter`, on
[docs.rs](https://docs.rs/quarb-mssql). It is built on
`quarb-relational`, the model the relational adapters share. Its
`connect` takes an ADO connection string as well.

More in [Quarb for SQL Users](https://quarb.org/guides/sql.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
