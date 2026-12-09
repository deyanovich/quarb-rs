# quarb-archive

The archive adapter of [Quarb](https://quarb.org), one path
language over everything tree-shaped. An archive is read as the
directory tree it holds: every entry is a node under its path, and
the content of a member is its value.

```text
$ qua '/* | %(:name; kind = (:traits | join(" ")))' east-room.zip
%(name = "catalogue.md"; kind = "file document")
%(name = "epic"; kind = "dir")
%(name = "lyric"; kind = "dir")
%(name = "notes.json"; kind = "file object")

$ qua '/epic/* | %(:name; :::size; :::compressed)' east-room.zip
%(name = "iliad.txt"; size = 38_B; compressed = 40_B)
%(name = "odyssey.txt"; size = 40_B; compressed = 37_B)

$ qua '/notes.json/rooms/*::' east-room.tar.gz
east
west
```

The two files are at <https://data.quarb.org/adapters/east-room.zip>
and <https://data.quarb.org/adapters/east-room.tar.gz>.

Zip, tar and 7z archives are read, a tar plain or compressed with
gzip, xz, bzip2 or zstd. An archive is known by its name or by its
first bytes. A file carries the trait `<file>`, a directory `<dir>`
and the root `<archive>`, and a directory that the archive only
implies is there as well. `:::size` is a member's size, a quantity
of bytes, and `:::compressed` its packed size where the format
keeps one.

A member that another adapter can parse is parsed where it stands,
so a path goes on from the archive into a JSON or a Markdown file
inside it, and into an archive inside the archive. `--no-graft`
keeps every member a leaf. A Word file is a zip archive inside and
mounts this way, part by part. A file compressed alone, such as
`library.json.gz`, mounts as the file inside. The adapter never
writes.

## Where it is used

`qua`, the command-line tool, mounts an archive through this crate:
`cargo install qua`. So do the session `quai` and the build for the
browser, where a 7z archive is refused. A RAR archive is read
behind the cargo feature `rar`, which `qua` turns on. In Rust the
adapter is `quarb_archive::ArchiveAdapter`, on
[docs.rs](https://docs.rs/quarb-archive).

More on [the archive adapter](https://quarb.org/adapters/archive.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
