# quarb-git

The git adapter of [Quarb](https://quarb.org), one path language
over everything tree-shaped. A repository is read as a graph of
commits with a tree of files under each. A commit's header is its
properties, its parents are links, and its children are the files
and directories as they stood at that commit.

```text
$ qua '/commits/* | %(:::short; ::author; ::subject)' git:scriptorium
%(short = "6a6ccdc"; author = "Aristarchus"; subject = "Merge the marginalia")
%(short = "7c08255"; author = "Aristarchus"; subject = "Restore the words Zenodotus struck")
%(short = "ea0e497"; author = "Aristarchus"; subject = "Mark the doubtful lines")
%(short = "94c431c"; author = "Zenodotus"; subject = "Book one of the Odyssey")
%(short = "40a483a"; author = "Zenodotus"; subject = "The first recension of the Iliad")

$ qua '/HEAD->parent | ::subject' git:scriptorium
Restore the words Zenodotus struck
Mark the doubtful lines

$ qua '/branches/main/* | %(:name; kind = (:traits | join(" ")); :::size)' git:scriptorium
%(name = "iliad.txt"; kind = "blob"; size = 53_B)
%(name = "notes"; kind = "tree"; size = 37_B)
%(name = "odyssey.txt"; kind = "blob"; size = 40_B)
```

`scriptorium` is a repository of five commits, by two authors, with
one merge.

The prefix `git:` before a directory mounts the repository in it.
The root holds `branches`, `tags`, `commits` and `HEAD`. A branch,
a tag and `HEAD` are each another name for a commit, with the same
properties and the same children. Under `commits` a name may be
anything git resolves to a commit: a hash, a unique prefix of one,
a ref, or `HEAD~1` in quotes. The date of a commit is an instant
with its offset, so it compares as time. A file's content is the
value of its node, so `/tags/v1/iliad.txt::` reads the file as it
stood at the tag. The link `parent` is walked backwards as well,
with `<-parent`. The repository is read through git's own
commands, and the adapter never writes.

## Where it is used

`qua`, the command-line tool, mounts a `git:` target through this
crate: `cargo install qua`. So do the session `quai` and the
Python package. In Rust the adapter is `quarb_git::GitAdapter`, on
[docs.rs](https://docs.rs/quarb-git).

More on [the git adapter](https://quarb.org/adapters/git.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
