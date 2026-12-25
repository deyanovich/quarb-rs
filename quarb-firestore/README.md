# quarb-firestore

The Google Firestore adapter of [Quarb](https://quarb.org), one
path language over everything tree-shaped. It mounts a database in
native mode, `firestore://PROJECT/DATABASE`, as a tree: the
collections stand at the root, a collection's documents are its
children, and a document holds its fields and, beside them, its
subcollections. A scalar field is a property of the document, and
a map or an array descends as child nodes.

A path alternates collections and documents, as the store does:
`/COLLECTION/DOCUMENT::FIELD` reads a field of a document, and a
subcollection is one more step below the document.

A field of the reference type is a reference, with no schema to
declare: `::FIELD-->` resolves it, and `->` walks every reference
field of a document as a crosslink. Read as a property, such a
field answers the path of the document it names. A field's kind is
a trait, `<list>` for an array and `<reference>` among them. A map
carries no trait: it is a node and nothing more, its `:kind` reads
`node`, and `<!*>` selects it. A document answers `:::n-fields`,
and every node `:::path`.
Collections and documents are read one level at a time, at the
first step into them, and kept for the run.

## Options of the mount

The target is `firestore://PROJECT/DATABASE`, where a database
with no name of its own is written `(default)`, and it is
read-only. A bearer token is read from the variable
`QUARB_GCP_TOKEN`, or else from `gcloud auth print-access-token`.
After the target:

- `account=EMAIL` names the account `gcloud` is asked for.

## Where it is used

`qua`, the command-line tool, mounts a `firestore://` target
through this crate: `cargo install qua`. In Rust the adapter is
`quarb_firestore::FirestoreAdapter`, on
[docs.rs](https://docs.rs/quarb-firestore).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
