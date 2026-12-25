# quarb-duckdb

The DuckDB adapter of [Quarb](https://quarb.org), one path
language over everything tree-shaped. A database file is read as a
tree two levels deep: the tables and views of one schema are the
children of the root, the rows are the children of a table, and a
column is a property of its row. The schema is `main` unless the
mount names another. A foreign key of one column is a crosslink
from row to row. The target is a file whose name ends in `.duckdb`
or `.ddb`.

A row is named by its primary key, so one row is a path of two
steps, `/TABLE/KEY`, and `::COLUMN` reads a column of it. A
foreign key is followed by the arrow after its column,
`::COLUMN-->`, and as a link under its label, the column's name
without a final `_id`. No join is written for either: the schema
says how the tables meet.

A column keeps its type: integers, floats and decimals are
numbers, a `TIMESTAMP` or a `DATE` is an instant, a `TIME` or an
`INTERVAL` is a duration, and a blob is bytes. A
view is read as a table is, so a Parquet file is read through a
view the database holds over `read_parquet('data.parquet')`.

The file is opened read-only. A table is read whole only when a
query asks for all of it, and a step reads the rows it lands on,
by key. Where a whole query can be said in SQL, DuckDB answers it,
and `--info` shows the statement.

## Options of the mount

Written after the file's name, `FILE?crosslinks=LABEL,LABEL`:

- `crosslinks=` changes no result. It holds the foreign keys of
  the named labels in memory, at the price of one whole read of
  their tables, and a reverse step along one is then a lookup.
- `schema=NAME` reads the tables and views of that schema in place
  of `main`: `shop.duckdb?schema=archive`. A schema the file does
  not have is refused, with the ones it has.

## Where it is used

`qua`, the command-line tool, mounts a `.duckdb` or a `.ddb` file
through this crate: `cargo install qua`. In Rust the adapter is
`quarb_duckdb::DuckdbAdapter`, on
[docs.rs](https://docs.rs/quarb-duckdb). It is built on
`quarb-relational`, the model the relational adapters share.
DuckDB itself is compiled into the crate.

More in [Quarb for SQL Users](https://quarb.org/guides/sql.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
