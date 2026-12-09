# quai

The interactive session of [Quarb](https://quarb.org), one path
language over everything tree-shaped. `quai` opens a prompt over
one or more sources and holds it. Each line you run takes a label,
`&1`, `&2`, and the label is the query itself, ready for a later
line to continue.

```sh
cargo install quai
```

`pip install quai` installs the same prompt from PyPI.

## A session

The file is an org chart: teams, their members, and the languages
each member knows. It is at <https://data.quarb.org/guides/org.json>.

```text
$ quai org.json
quai - interactive Quarb over org.json (in-process).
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
&5 &1[/langs/*:: = 'Go']::name
   ada
   eu
```

`&1` is the walk, held. The lines after it continue it, with a
projection, a count and two predicates, and nothing is rebuilt
between them. The predicate of `&5` reaches into each member's
list of languages in place.

## The prompt's own words

- `&_` is the line before this one.
- `def &staff: [::level = 'staff'];` names a fragment for the rest
  of the session, and `&1&staff` applies it.
- `&N!` runs line N again on the source as it is now. `&N=`
  reprints what line N printed when it first ran. Over a source
  that moves, the two differ.
- `| ,name` keeps a value in the session's memory, and `$,name`
  reads it on a later line.
- `:history` lists the fragments the session holds, and `:help`
  the rest of these words. A line that opens with a colon is a
  command to the session, as at vim's command line, and no part of
  a query.
- `man count` prints a command's page at the prompt.

## A session as a file

A `.quai` file holds a session: a cell is a line indented by four
spaces, and the prose between the cells is Markdown.
`quai --run FILE.quai SOURCES` runs the cells in order and prints
the transcript the prompt would have printed, so a session can be
kept beside its data and replayed.

## Sources

`quai` mounts what `qua`, the command-line tool, mounts: a file, a
directory, a database, a repository, and several at once, each under
a name of its own. `--daemon` backs the session with a resident
process that reads the source once.

The Python command libraries are behind features, as in `qua`:
`cargo install quai --features python-libs`.

## Where to read more

- [The quai Guide](https://quarb.org/guides/quai.html) walks one
  session from its first path to a file that replays it.
- The same prompt runs in the browser, with nothing to install, at
  <https://demo.quarb.org/quai.html>.
- In Jupyter the Quarb kernel runs the same cells:
  [The Quarb Jupyter Guide](https://quarb.org/guides/jupyter.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
