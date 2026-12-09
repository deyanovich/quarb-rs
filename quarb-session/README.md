# quarb-session

The session of [Quarb](https://quarb.org), one path language over
everything tree-shaped. It is the library behind `quai`, the
interactive prompt. A session holds its sources and the history of
its lines: every line that runs takes a label, `&1`, `&2`, and the
label is the query itself, which a later line continues.

It is a part of the tools and no adapter. The prompt `quai` and
its build for the browser are built on it, and it is built on the
engine and on the adapters a session mounts. Its work shows
wherever a session runs, at the prompt or from a file:

```text
$ cat org-session.quai
# Who knows Go

The members of every team, then those among them who know Go.

    /teams/*/members/*

    &1[/langs/*:: = 'Go']::name | ,go

    $,go | count

$ quai --run org-session.quai org.json
&1  /teams/*/members/*
    /teams/1/members/1
    /teams/1/members/2
    /teams/2/members/1
    /teams/2/members/2
    /teams/3/members/1
    /teams/3/members/2

&2  &1[/langs/*:: = 'Go']::name | ,go

&3  $,go | count
    2
```

The two files are at <https://data.quarb.org/guides/org-session.quai>
and <https://data.quarb.org/guides/org.json>.

A cell of the file is a line indented by four spaces. The second
cell continues the first by its label and keeps its answer in the
session's memory under a name, `| ,go`, and the third reads it
back with `$,go`. `&N!` runs a line again on the source as it is
now, and `&N=` reprints what the line printed when it first ran.

## Where it is used

`quai` is the session at a terminal: `cargo install quai`. In Rust
a `Session` stands on two parts that a host supplies: an
`Executor`, where the sources are held and the queries run, and a
`Store`, where the session is kept. `LocalExecutor` runs in the
host's own process, `FileStore` keeps the session in a file and
`MemStore` keeps nothing, on
[docs.rs](https://docs.rs/quarb-session).

More in [The quai Guide](https://quarb.org/guides/quai.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
