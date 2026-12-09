# quarb-time

The time library of [Quarb](https://quarb.org), one path language
over everything tree-shaped. It holds instants and durations (ISO
8601 and the compact forms, `strptime` and `strftime` under a
locale's names), periods and grains, time expressions in eleven
languages, and the calendar names behind them.

It is a part of the engine and no adapter: the crate `quarb` is
built on it and re-exports its modules, and it uses no other crate
of the workspace. Its work shows in any query that reads a date:

```text
$ qua '= 1900-01-01 + 12d'
1900-01-13

$ qua '= "6 de outubro de 1899" | strptime("%d de %B de %Y"; pt)'
1899-10-06

$ qua '= "September 30, 1659" | timex(en)'
%(text = "September 30, 1659"; at = 0; kind = "date"; value = "1659-09-30"; grain = "day")
```

## Where it is used

`qua` is the command-line tool: `cargo install qua`. In Rust the
modules are `temporal`, `period`, `timex`, `datenames`, `calendar`,
`calnames`, `durnames` and `regional`, on
[docs.rs](https://docs.rs/quarb-time).

More in the manual, under
[Dates and Times](https://quarb.org/manual.html#dates-and-times).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
