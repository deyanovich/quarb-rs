# quai

The interactive session of [Quarb](https://quarb.org), one path
language over everything tree-shaped. `quai` opens a prompt over
one or more sources and holds it. Each line that runs takes a
label, `&1`, `&2`, and the label is the query itself, ready for a
later line to continue.

```sh
pip install quai
```

## A session

The file is an org chart: teams, their members, and the languages
each member knows. It is at <https://data.quarb.org/guides/org.json>.

```text
$ quai org.json
quai - interactive Quarb over org.json.  :help for commands, :quit (or Ctrl-D) to leave.
&1 /teams/*/members/*
/teams/1/members/1
/teams/1/members/2
/teams/2/members/1
/teams/2/members/2
/teams/3/members/1
/teams/3/members/2
&2 &1::name
ada
bo
cy
di
eu
fi
&3 &1 @| count
6
&4 &1[::level = 'staff']::name
ada
cy
```

`&1` is the walk, held. The lines after it continue it, with a
projection, a count and a predicate, and nothing is read again
between them.

## The prompt's own words

- `&N=` reprints what line N printed when it ran.
- `def &staff: [::level = 'staff'];` names a fragment for the rest
  of the session, and `&1&staff` applies it.
- `:history` lists the fragments the session holds, `:reset`
  starts over, `:help` lists these words and `:quit` leaves. A
  line that opens with a colon is a command to the session and no
  part of a query.

## Sources

This package is the prompt in Python over the package `quarb`,
which pip installs with it. A session reads what that package
reads: a file of JSON, YAML, TOML, CSV, XML, HTML or Markdown, a
SQLite database, a spreadsheet, an archive, a directory, a repository
(`git:PATH`) and source code. Several sources named on the command
line stand under one root, each under its name, so one query
relates them.

The prompt over every adapter, with the session's memory, the
commands' pages and sessions kept as files, is the build from
Rust: `cargo install quai`.

## Where to read more

- [The quai Guide](https://quarb.org/guides/quai.html) walks one
  session of the whole prompt, from its first path on.
- The prompt runs in the browser, with nothing to install, at
  <https://demo.quarb.org/quai.html>.

## License

Dual-licensed under either of MIT or Apache-2.0, at your option.
