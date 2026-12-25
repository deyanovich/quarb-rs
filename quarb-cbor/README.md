# quarb-cbor

The CBOR adapter of [Quarb](https://quarb.org), one path language
over everything tree-shaped. A CBOR document (RFC 8949) is read as
the JSON adapter reads a JSON document: maps, arrays and scalars
are all nodes, each named by its key or by its ordinal, counted
from one. The target is a file whose name ends in `.cbor`:
`qua QUERY FILE.cbor`.

A scalar's trait is its CBOR type, `<string>`, `<number>`,
`<boolean>`, `<bytes>`, `<null>` or `<instant>`, with `<scalar>`
beside it. An array carries `<list>`. A map carries no trait: it is
a node and nothing more, its `:kind` reads `node`, and `<!*>`
selects it. An entry of a map that holds a scalar is also a
property of the map. The metadata are `:::type`, `:::length`,
`:::size` and `:::tag`, and `:::type` answers CBOR's own word,
`map` and `array` for the two containers.

A key that is no text, an integer or a boolean, names its node by
the text it renders as. A float key is named as Quarb writes the
float, `2.0`, `1e+16` or `nan`, so the whole number 2 and the float
2.0 are two names. A byte string's value is its bytes in lowercase
hex, and `:::size` is their number, a quantity of bytes.
The time tags 0 and 1 are read as instants, which compare on the
timeline. Any other tag leaves the node as its content, with the
tag's number at `:::tag`.

The prefix `cbor2:` takes the property reading of the JSON adapter:
maps and arrays are the only nodes, and a scalar is a value of its
map.

A file may hold several data items one after another, a CBOR
sequence (RFC 8742). It mounts as their list: the root is a list
node, and each item is a member named by its ordinal, in the file's
order, as the members of a CBOR array of the same items are. A file
of one item is that item.

## Where it is used

`qua`, the command-line tool, mounts a `.cbor` file through this
crate: `cargo install qua`. In Rust the adapter is
`quarb_cbor::CborAdapter`, on [docs.rs](https://docs.rs/quarb-cbor).

More on this tree under [the JSON adapter](https://quarb.org/adapters/json.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
