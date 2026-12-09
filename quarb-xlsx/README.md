# quarb-xlsx

The spreadsheet adapter of [Quarb](https://quarb.org), one path
language over everything tree-shaped. A workbook is read as a
database is, without the keys a database declares: every sheet is
a node under the root, every row below the header is a node under
its sheet, and a cell is a property of its row, named by the header.

```text
$ qua '/* | %(:name; kind = (:traits | join(" ")); :::n-rows)' ledger.xlsx
%(name = "scrolls"; kind = "sheet"; n-rows = 4)
%(name = "loans"; kind = "sheet"; n-rows = 2)

$ qua '/scrolls/* | %(:name; ::title; ::lines)' ledger.xlsx
%(name = "2"; title = "Iliad"; lines = 15693)
%(name = "3"; title = "Odyssey"; lines = 12109)
%(name = "4"; title = "Theogony"; lines = 1022)
%(name = "5"; title = "Hymn to Aphrodite"; lines = null)

$ qua '/scrolls/* @| sum(--of=::lines)' ledger.xlsx
28824
```

The file is at <https://data.quarb.org/adapters/ledger.xlsx>.

A sheet is named as its tab is, and a row by its number in the
spreadsheet, so the first record is `2`. A cell keeps the type it
has in the workbook: a number is a number, text is text, and an
empty cell is null. An empty or repeated header cell gets a name
by its column, `c2` for the second, and the mount warns of it. A
sheet tells its `:::columns` and its `:::n-rows`.

A workbook declares no keys, so nothing links a row of one sheet to
a row of another by itself. The correlation operator `<=>` relates
two sheets on a condition, and a model file declares a reference
between them. The adapter reads `.xlsx`, `.xls`, `.ods`, `.xlsm`,
`.xlsb` and `.xlam` files, whole, and never writes.

## Where it is used

`qua`, the command-line tool, mounts a workbook through this crate:
`cargo install qua`. So does the session `quai`. In Rust the adapter
is `quarb_xlsx::XlsxAdapter`, on [docs.rs](https://docs.rs/quarb-xlsx).

More on [the spreadsheet adapter](https://quarb.org/adapters/xlsx.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
