# quarb-mysql

The MySQL and MariaDB adapter of [Quarb](https://quarb.org), one
path language over everything tree-shaped. A database is read as a
tree two levels deep: the tables are the children of the root, the
rows are the children of a table, and a column is a property of
its row. A foreign key of one column is a crosslink from row to
row. The target is a URL, `mysql://USER:PASS@HOST[:PORT]/DB`.

A row is named by its primary key, so one row is a path of two
steps, `/TABLE/KEY`, and `::COLUMN` reads a column of it. A
foreign key is followed by the arrow after its column,
`::COLUMN-->`, and as a link under its label, the column's name
without a final `_id`. No join is written for either: the schema
says how the tables meet.

Integers and floats arrive as numbers, the character types as
text, and a blob or a binary string as bytes. A value of any other
type (a decimal, a date, a time, a json) arrives as a text. Beside
a number or an instant, a text that writes one is read as it, in a
comparison and in arithmetic.

The schema is read at the mount. A table is read whole only when a
query asks for all of it, and a step reads the rows it lands on,
by key. Where a whole query can be said in SQL, the server answers
it, and `--info` shows the statement. The adapter reads the
database and never writes to it.

## Options of the mount

In the URL's query string:

- `crosslinks=LABEL,LABEL` changes no answer. It holds the foreign
  keys of the named labels in memory, at the price of one whole
  read of their tables, and a reverse step along one is then a
  lookup.

The pairs that are no option of the mount reach the driver as
written, `socket=/run/mysqld/mysqld.sock` among them for a server
on the same machine.

## Where it is used

`qua`, the command-line tool, mounts a `mysql://` target through
this crate: `cargo install qua`. In Rust the adapter is
`quarb_mysql::MysqlAdapter`, on
[docs.rs](https://docs.rs/quarb-mysql). It is built on
`quarb-relational`, the model the relational adapters share.

More in [Quarb for SQL Users](https://quarb.org/guides/sql.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
