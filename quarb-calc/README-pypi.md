# quarb-calc

The Quarb Calculator of [Quarb](https://quarb.org), one path
language over everything tree-shaped. Its command is `qc`: `qua`
with every adapter off. It has the values of the language and
their arithmetic, dates and durations, units, lists, records and
tables, and the whole standard library of commands, with no source
to mount.

```sh
pip install quarb-calc
```

```text
$ qc 3 + 5
8

$ qc '@(1; 2; 3) | * 2'
@(2; 4; 6)

$ qc '1900-01-01 + 12d'
1900-01-13

$ seq 5 | qc -l '@| sum'
15
```

`qc` joins the words of its command line with single spaces into
one expression, so arithmetic over numbers and shell variables
needs no quotes. Quote what the shell takes for itself: `|`, `;`,
`*`, `$` and the parentheses. What the shell pipes in is the
topic: `qc` reads its standard input whole, as one text, and
parses nothing. With `-l` every line of the input is a thread of
its own, so a command answers line by line and `@|` gathers the
lines.

`qc` runs what `qua` runs after the expression head `=`, which it
accepts and does not ask for. A query that reads a source is
refused with a line that names `qua`. It is the same code as
`qua`, built without the adapters, so a rule of values holds in
both, and the output forms are `qua`'s: `--json`, `--jsonl`,
`--csv` and `--pretty`.

## The wheel

The wheel is the command and its packaging: no Python runs inside
it and nothing else is installed with it. One wheel a platform
serves every Python 3, on Linux (x86_64 and aarch64), macOS (Intel
and Apple silicon) and Windows (x86_64).
`cargo install quarb-calc` builds the same command from source.
The whole command line, with its sources, is the package
`quarb-full`, and the library to import is `quarb`.

More in [The Quarb Calculator](https://quarb.org/guides/calculator.html).

## License

Dual-licensed under either of MIT or Apache-2.0, at your option.
