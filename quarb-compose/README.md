# quarb-compose

The graft of [Quarb](https://quarb.org), one path language over
everything tree-shaped. A file in a directory, a member of an archive
or an object in a bucket is a leaf of its tree, and its content is
often a tree in another notation. This crate opens such a leaf:
the parsed content stands under it, and a path goes on from the
one notation into the other.

It is a part of the engine and no door to a source of its own. It
wraps the adapter of the outer tree and is built on the adapters
of the notations it opens, JSON, XML, HTML, CSV, Markdown, YAML,
TOML and archives among them. Its work shows where a path crosses
into a file:

```text
$ qua '/notes.json/keeper::' east-room.zip
Callimachus

$ qua '/notes.json/rooms/*' east-room.zip
/notes.json!/rooms/1
/notes.json!/rooms/2

$ qua '/east-room.zip/notes.json/keeper::' shipment.zip
Callimachus

$ qua --no-graft '/notes.json/keeper @| count' east-room.zip
0
```

The two files are at <https://data.quarb.org/adapters/east-room.zip>
and <https://data.quarb.org/adapters/shipment.zip>.

The leaf itself answers the children of what it holds, so no node
stands between a file and its content. A leaf is read and parsed
when a path first enters it, and a leaf no path enters is never
read. A locator marks the crossing with `!`, as the second command
prints it. A graft opens grafts in turn: the third command goes
from one archive into the archive inside it and on into a JSON
file. The members of an archive open without a word, the files of
a directory open under `--graft`, and `--no-graft` leaves every leaf
a leaf.

## Where it is used

`qua` is the command-line tool: `cargo install qua`. The session
behind `quai` grafts through this crate as well. In Rust the
wrapper is `quarb_compose::ComposeAdapter`, on
[docs.rs](https://docs.rs/quarb-compose).

More on [the archive adapter](https://quarb.org/adapters/archive.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
