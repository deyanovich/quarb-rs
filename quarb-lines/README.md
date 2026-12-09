# quarb-lines

The lines adapter of [Quarb](https://quarb.org), one path language
over everything tree-shaped. Any text file is read line by line:
every line is a `line` node under the root, in the order of the
file, and the text of the line is its value.

```text
$ cat proem.txt
Sing, goddess, the wrath of Achilles,
  son of Peleus.

The wrath that brought
ten thousand griefs.

$ qua '//line<!blank> @| count' lines:proem.txt
4

$ qua '/line[:: *= "wrath"] | %(::n; text = ::)' lines:proem.txt
%(n = 1; text = "Sing, goddess, the wrath of Achilles,")
%(n = 4; text = "The wrath that brought")

$ qua '/line[-1]::' lines:proem.txt
ten thousand griefs.
```

The file is at <https://data.quarb.org/adapters/proem.txt>.

The prefix `lines:` before a file's name mounts it this way,
whatever its extension. The text of a line is kept as it stands,
leading spaces included, and a line of nothing but white space
carries the trait `<blank>`. A line tells its number, `:::n`,
counted from one, and whether it is blank, `:::blank`. It has no
properties of its own, so the two also answer to two colons. The
root tells the totals, `:::n-lines` and `:::n-blank`. A number in
brackets picks a line by ordinal, from the start or from the end.

## Options of the mount

Written after the file's name, `lines:FILE?encoding=latin1`:

- `encoding=` for a file that is not UTF-8.

## Where it is used

`qua`, the command-line tool, mounts a `lines:` target through this
crate: `cargo install qua`. So does the session `quai`. In Rust the
adapter is `quarb_lines::LinesAdapter`, on
[docs.rs](https://docs.rs/quarb-lines).

More on [the lines adapter](https://quarb.org/adapters/lines.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
