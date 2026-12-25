# quarb-json

The JSON adapter of [Quarb](https://quarb.org), one path language
over everything tree-shaped. A JSON document is read as a tree:
objects, arrays and scalars are all nodes, each named by the key or
the ordinal that leads to it. A field that holds a scalar is also a
property of its object.

```text
$ cat library.json
{
  "library": "Alexandria",
  "founded": -283,
  "open": true,
  "keeper": {"name": "Callimachus", "since": -260},
  "shelves": [
    {"id": 1, "subject": "epic", "scrolls": ["Iliad", "Odyssey"]},
    {"id": 2, "subject": "history", "scrolls": ["Histories"], "keeper": {"$ref": "#/keeper"}},
    {"id": 3, "subject": "lyric", "scrolls": [], "note": null}
  ]
}

$ qua '/shelves/2/scrolls/*::' library.json
Histories

$ qua '/shelves/* | %(::id; ::subject)' library.json
%(id = 1; subject = "epic")
%(id = 2; subject = "history")
%(id = 3; subject = "lyric")

$ qua "/shelves/2/keeper::'\$ref'--> | %(::name; ::since)" library.json
%(name = "Callimachus"; since = -260)
```

The file is at <https://data.quarb.org/adapters/library.json>.

Ordinals count from one, and the root has no name. A scalar's trait
is its JSON type, `<string>`, `<number>`, `<boolean>` or `<null>`,
with `<scalar>` beside it, and an array's is `<list>`. An object
carries no trait: its `:kind` is `node`, and `<!*>` selects it.
`:::type` and `:::length` are metadata, and `:::type` answers
`object` and `array` for the two containers. A property named `$ref`
holds a JSON Pointer, and the resolution arrow `-->` follows it. A
`.jsonl` or `.ndjson` file is JSON Lines, its lines the children of
the root. The prefix `json2:` takes the property reading: objects
and arrays are the only nodes, and a scalar is a value of its object.

## Where it is used

`qua`, the command-line tool, mounts a `.json` file through this
crate: `cargo install qua`. So do the session `quai`, the Python
package and the build for the browser. `qua` reads JSON on standard
input as well. The YAML and TOML adapters read their documents into
its tree. In Rust the adapter is `quarb_json::JsonAdapter`, on
[docs.rs](https://docs.rs/quarb-json).

More on [the JSON adapter](https://quarb.org/adapters/json.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
