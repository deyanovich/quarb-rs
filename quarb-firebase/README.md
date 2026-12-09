# quarb-firebase

The Firebase Realtime Database adapter of
[Quarb](https://quarb.org), one path language over everything
tree-shaped. Such a database is one JSON tree behind a REST
interface, and `firebase://HOST/PATH` mounts it, or a subtree of
it, as it stands: the fields of an object and the items of an
array are named children, and a scalar is a node that carries its
value.

Nothing is fetched whole. A node is read by one request at the
first step onto it, which answers the value of a scalar or the
keys of a container, and is kept for the run. `::field` reads one
field by a request of its own. A descendant search, `//name`,
reads every node it passes. A container whose listing the database
refuses is opaque: a step by a literal name into it succeeds, and
a wildcard over it finds nothing.

The database declares no references. `-->` takes a reference label
that names a container under the root: `::FIELD-->CONTAINER` reads
the field and resolves to the child of that container which its
value names. A document of declared references,
`{"refs": {"FIELD": "CONTAINER"}}`, which `qua` takes by `--refs`,
lets a bare `-->` resolve the declared fields and `->` walk them
as crosslinks. A node answers `:::path`, `:::type`, its JSON kind,
and `:::length`.

## Options of the mount

The target is `firebase://HOST/PATH`, read over HTTPS, and it is
read-only. What stands after `?` is sent with every request as it
is written:

- `auth=…` or `access_token=…` authenticates against a private
  database, and a public one needs neither.

## Where it is used

`qua`, the command-line tool, mounts a `firebase://` target
through this crate: `cargo install qua`. In Rust the adapter is
`quarb_firebase::FirebaseAdapter`, and `quarb_firebase::parse_refs`
reads the document of declared references, on
[docs.rs](https://docs.rs/quarb-firebase).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
