# quarb-datastore

The Google Cloud Datastore adapter of [Quarb](https://quarb.org),
one path language over everything tree-shaped. It mounts a
database of Firestore in Datastore mode, `datastore://PROJECT`, as
a tree: the kinds stand at the root, a kind's entities are its
children, named by the name or the number of their key, and what
Datastore calls the properties of an entity are the tree below it.
A scalar one is also read as a property of the node.

`/KIND/KEY::PROPERTY` reads a property of an entity. An entity
under an ancestor is named by the whole path of its key, each part
written `KIND:ID`, with `/` between the parts.

A property that holds a key is a reference, with no schema to
declare: `::PROPERTY-->` resolves it, and `->` walks every key
property of an entity as a crosslink, labelled by the property.
Read as a property, such a value answers `KIND/ID`. A kind has the
trait `<kind>`, an entity `<entity>`, and a key property `<key>`.
A kind answers `:::n-entities`, and every node `:::path`. A kind's
entities are read at the first step into it and kept for the run.

## Options of the mount

The target is `datastore://PROJECT[/DATABASE]`, where a project
alone means its default database, and it is read-only. A bearer
token is read from the variable `QUARB_GCP_TOKEN`, or else from
`gcloud auth print-access-token`. After the target:

- `account=EMAIL` names the account `gcloud` is asked for.

## Where it is used

`qua`, the command-line tool, mounts a `datastore://` target
through this crate: `cargo install qua`. In Rust the adapter is
`quarb_datastore::DatastoreAdapter`, on
[docs.rs](https://docs.rs/quarb-datastore).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
