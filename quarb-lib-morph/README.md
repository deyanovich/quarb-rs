# quarb-lib-morph

The pymorphy3 command library of [Quarb](https://quarb.org), one
path language over everything tree-shaped. It wraps pymorphy3, a
morphological analyser of Russian, as five commands under the
prefix `morph:`: `lemma`, `tag`, `pos`, `parse` and `inflect`.

```text
$ qua '//token<word>::lower | morph:pos @| frequencies(6) @| pretty' corpus:kapitanskaya-dochka.txt
value     n
-----  ----
NOUN   7829
VERB   4522
NPRO   3425
PREP   3200
ADJF   2930
CONJ   2861

$ qua '= "стали" | morph:parse(-n=2)' corpus:kapitanskaya-dochka.txt
@%(@(lemma; tag; pos; score); %("стать"; "VERB,perf,intr plur,past,indc"; "VERB"; 0.975342); %("сталь"; "NOUN,inan,femn sing,gent"; "NOUN"; 0.010958))

$ qua '= "дочка" | morph:inflect(--case=gent --number=plur)' corpus:kapitanskaya-dochka.txt
дочек
```

The text is at <https://data.quarb.org/recipes/ru/kapitanskaya-dochka.txt>.
The last two queries open with `=`, which reads no source: they
answer the same with no target.

A command takes the word from the pipe, and a node goes in by its
text. After `|` it answers for the word of each thread, and after
`@|` for every word of the stream. `lemma` answers the normal form
of the word's most likely parse, `tag` its grammemes as OpenCorpora
writes them, and `pos` its part of speech. `parse` answers every
parse with its score, the most likely first, and `-n` bounds their
number. `inflect` puts the word in the form its options name:
`--case`, `--number`, `--gender`, `--person`, `--tense` and five
more.

## Where it is used

`qua`, the command-line tool, has the library when it is built
with the feature `morph`: `cargo install qua --features morph`.
The feature `python-libs` builds in all five Python libraries. The
build needs a Python with its development headers, and a run needs
the analyser and its dictionaries:
`pip install pymorphy3 pymorphy3-dicts-ru`. Where they are
missing, a query that names the library is refused with that line.
`pip install quarb-full` installs a `qua` that has the five
libraries. In Rust the library is `quarb_lib_morph::Morph`, on
[docs.rs](https://docs.rs/quarb-lib-morph).

More in the manual, under
[Command Libraries](https://quarb.org/manual.html#ch:libraries).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
