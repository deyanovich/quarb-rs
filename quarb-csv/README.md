# quarb-csv

The CSV adapter of [Quarb](https://quarb.org), one path language
over everything tree-shaped. A CSV or TSV file is read as a table:
every record is a `row` node under the root, and every column is a
property of the row, named by the header.

```text
$ cat ships.csv
leader,region,ships,note
Agamemnon,Mycenae,100,
Nestor,Pylos,90,the eldest
Diomedes,Argos,80,
Odysseus,Ithaca,12,
Achilles,Phthia,50,withdrew

$ qua '/row[::ships > 60]::leader' ships.csv
Agamemnon
Nestor
Diomedes

$ qua '/row @| sum(--of=::ships)' ships.csv
332
```

The file is at <https://data.quarb.org/adapters/ships.csv>.

The first record is the header. A cell is a text as it stands in
the file. Beside a number, a cell that writes one is read as it,
in a comparison and in arithmetic. An empty cell is a missing
value.

## Options of the mount

Written after the file's name, `grain.csv?delimiter=semicolon`:

- `delimiter=` takes a character or one of four words, `comma`,
  `semicolon`, `tab` and `pipe`. Without it the extension decides:
  tabs for `.tsv`, commas for `.csv`.
- `decimal=comma` for a file that writes `3,5`.
- `null=NA` for a word that stands for a missing value.
- `encoding=` for a file that is not UTF-8.

## Where it is used

`qua`, the command-line tool, mounts a `.csv` or a `.tsv` file
through this crate: `cargo install qua`. So do the session `quai`,
the Python package and the build for the browser. In Rust the
adapter is `quarb_csv::CsvAdapter`, on
[docs.rs](https://docs.rs/quarb-csv).

More on [the CSV adapter](https://quarb.org/adapters/csv.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
