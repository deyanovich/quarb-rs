# quarb-sql

The SQL bridge of [Quarb](https://quarb.org), one path language
over everything tree-shaped. It translates a `SELECT` statement
into the Quarb query that answers the same, and a Quarb query back
into SQL. A statement it reads and cannot translate exactly is
refused, and the refusal names the construct.

```text
$ sql2quarb "SELECT title FROM tracks WHERE price <> 0.99"
/tracks/*[::price != null && ::price != 0.99] | ::title

$ qua --sql "SELECT title FROM tracks WHERE secs > 400" music.db
Mars
Venus
Jupiter
Quartet No.4

$ quarb2sql '/tracks/*[::secs > 400]::title'
SELECT title FROM tracks WHERE secs > 400
```

The file is at <https://data.quarb.org/guides/music.db>.

What translates: the columns of one table, `DISTINCT`, `WHERE`,
the aggregates with `GROUP BY` and `HAVING`, one `JOIN` or
`LEFT JOIN`, `ORDER BY` and `LIMIT`. A condition holds where SQL
finds it true, so `<>` leaves out the rows whose cell is NULL, and
the translation writes that test out, as in the first line above.
A `JOIN` answers a row for every matching pair, so it becomes the
correlation that keeps every witness, `<=>*`. A statement of
several columns answers one table, and a statement of one column
its values.

Any statement that is no `SELECT` is refused. A `CASE` and a
subquery lie outside the subset the bridge reads and are reported
as syntax errors. In three places the databases themselves
disagree, and a note on standard error names each: where a NULL
key sorts, whether `LIKE` folds case, and how `MIN` and `MAX`
order text.

## Where it is used

`qua`, the command-line tool, takes a statement with `--sql`:
`cargo install qua`. The Python package translates with
`quarb.translate(source, "sql")`. The crate builds two tools of
its own, `sql2quarb` and `quarb2sql`: `cargo install quarb-sql`.
In Rust the functions are `quarb_sql::translate` and `export`, on
[docs.rs](https://docs.rs/quarb-sql).

More in [Quarb for SQL Users](https://quarb.org/guides/sql.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
