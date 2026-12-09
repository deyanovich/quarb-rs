# quarb-fs

The filesystem adapter of [Quarb](https://quarb.org), one path
language over everything tree-shaped. A directory is read as it
stands: every file, directory and symlink is a node named by its
file name, and the content of a file is its value.

```text
$ qua '/* | %(:name; kind = (:traits | join(" ")))' east-room
%(name = "catalogue.md"; kind = "file text md")
%(name = "epic"; kind = "dir")
%(name = "first"; kind = "symlink")
%(name = "lyric"; kind = "dir")
%(name = "notes.json"; kind = "file data json")

$ qua '//*<file>[:::size > 38_B] | :name' east-room
catalogue.md
odyssey.txt
notes.json

$ qua '/first->target | :name-path' east-room
/epic/iliad.txt
```

An entry carries the trait `<dir>`, `<file>` or `<symlink>`. A file also
carries the class of its extension, such as `<text>`, `<code>`, `<data>`
or `<image>`, and the extension itself. Its metadata are `:::size`, a
quantity of bytes, `:::extension`, `:::modified`, and on Unix `:::mode`
and `:::permissions`. An entry prints as its path under the mount, and
`:::fspath` is where it is on the disk, as the mount's target wrote it:
`east-room/epic/iliad.txt` for a mount of `east-room`. A symlink has a
crosslink named `target` to the entry it points at, and the walk follows
no symlink. An entry whose name begins with a dot is left out, and so is
what a `.gitignore` or an `.ignore` file excludes: `--hidden` and
`--no-ignore` bring them in. The tree is walked once, at the mount.

## Options of the mount

Written after the directory's name, `east-room?include=*.md`:

- `include=` takes a pattern, and the mount lists the files it
  names and no others.
- `graft` parses every file whose name says what it holds, so a
  path goes on into a JSON or a Markdown file. The flag `--graft`
  does the same.
- `format=` names the notation that every file is read as.

## Where it is used

`qua`, the command-line tool, mounts a directory through this
crate: `cargo install qua`. In Rust the adapter is
`quarb_fs::FsAdapter`, on [docs.rs](https://docs.rs/quarb-fs).

More on [the filesystem adapter](https://quarb.org/adapters/fs.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
