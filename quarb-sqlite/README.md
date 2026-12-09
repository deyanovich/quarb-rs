# quarb-sqlite

The SQLite adapter of [Quarb](https://quarb.org), one path
language over everything tree-shaped. A database is read as a tree
two levels deep: the tables are the children of the root, the rows
are the children of a table, and a column is a property of its
row. A foreign key of one column is a crosslink from row to row.

```text
$ qua '/authors/homer | %(::name; ::born)' library.db
%(name = "Homer"; born = null)

$ qua '/scrolls/* | %(::title; by = ::author-->::name)' library.db
%(title = "Iliad"; by = "Homer")
%(title = "Odyssey"; by = "Homer")
%(title = "Theogony"; by = "Hesiod")
%(title = "Works and Days"; by = "Hesiod")

$ qua '/authors/homer<-author | ::title' library.db
Iliad
Odyssey
```

The file is at <https://data.quarb.org/adapters/library.db>.

A row is named by its primary key, or by its row id where no one
column is the key. A value keeps its type: an integer or a real is
a number, text is text, a blob is bytes and `NULL` is null. A
foreign key is followed by the arrow after its column,
`::author-->`, and as a link under its label, the column's name
without a final `_id`. The file is opened read-only. A table is
read whole only when a query asks for all of it, and a step reads
the rows it lands on, by key. Where a whole query can be said in
SQL, the database answers it, and `--info` shows the statement.

## Options of the mount

Written after the file's name, `FILE?crosslinks=LABEL,LABEL`:

- `crosslinks=` changes no answer. It holds the foreign keys of
  the named labels in memory, at the price of one whole read of
  their tables, and a reverse step along one is then a lookup.

## Where it is used

`qua`, the command-line tool, mounts a `.db`, a `.sqlite` or a
`.sqlite3` file through this crate: `cargo install qua`. So do the
session `quai` and the Python package. In Rust the adapter is
`quarb_sqlite::SqliteAdapter`, on
[docs.rs](https://docs.rs/quarb-sqlite). It is built on
`quarb-relational`, the model the relational adapters share. The
feature `bundled` builds SQLite into the crate.

More on [the SQLite adapter](https://quarb.org/adapters/sqlite.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
