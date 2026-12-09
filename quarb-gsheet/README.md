# quarb-gsheet

The Google Sheets adapter of [Quarb](https://quarb.org), one path
language over everything tree-shaped. A spreadsheet in Google
Sheets is read as the spreadsheet adapter reads a workbook: every
sheet is a node under the root, every row below the header is a
node under its sheet, and a cell is a property of its row, named by
the header. The target is `gsheet://SPREADSHEET_ID[?key=APIKEY]`.

The ID is the long segment of the spreadsheet's address. A row is
named by its number in the sheet, so the first record is `2`. A
cell arrives with the type it has: a number is a number, and an
empty cell is null. An empty or repeated header cell gets a name by
its column, `c2` for the second. A spreadsheet declares no keys.

The whole spreadsheet is read when it is mounted, with one request
for the names of the sheets and one for the cells of each sheet.
The adapter never writes.

## Options of the mount

- `key=` is an API key, which is enough for a spreadsheet that is
  readable by link. Without it the variable `QUARB_GSHEET_KEY` is
  read.

A private spreadsheet takes a bearer token in the variable
`QUARB_GCP_TOKEN`, with the scope `spreadsheets.readonly`.

## Where it is used

`qua`, the command-line tool, mounts a `gsheet://` target through
this crate: `cargo install qua`. In Rust the adapter is
`quarb_gsheet::GsheetAdapter`, on
[docs.rs](https://docs.rs/quarb-gsheet).

More on this mapping under [the spreadsheet adapter](https://quarb.org/adapters/xlsx.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
