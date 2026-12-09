# quarb-jq

The jq bridge of [Quarb](https://quarb.org), one path language
over everything tree-shaped. It translates a jq filter into the
Quarb query that answers the same over a JSON document, and a
Quarb query back into jq. A construct with no exact counterpart is
refused, and the refusal names it.

```text
$ jq2quarb '[.books[].price] | add'
/books/*/price:: @| sum

$ qua --jq '[.books[].price] | add' store.json
68.99

$ qua --jq '.books[0] | keys' store.json
error KEYS_NOT_TRANSLATED (jq): keys: of an array jq answers the indices from zero, where Quarb names the items from one (an object's keys agree). Or pass --lenient: qua man KEYS_NOT_TRANSLATED

$ quarb2jq '/books/*[2..3]/title::'
.books[1:3][].title
```

The file is at <https://data.quarb.org/guides/store.json>.

What translates: a key, `.[]`, an index and a slice, with pipes
between them, `select(…)` over comparisons, `has("key")`, `and`
and `or`, and the functions `length`, `add`, `min`, `max`, `join`
and `map` of a path. jq counts the items of an array from zero and
Quarb names them from one, so `.[1:3]` is `[2..3]`.

`sort_by`, `min_by`, `max_by`, `group_by` and `unique_by` are
refused, and the refusal gives the query to write by hand.
`--lenient` takes the nearest form where there is one and warns of
each place where the answer can differ. Where an exact translation
is known to part from jq on some documents, a note on standard
error says where: jq tells the kinds of JSON apart in a
comparison, and Quarb compares the values.

## Where it is used

`qua`, the command-line tool, takes a jq filter with `--jq`:
`cargo install qua`. The Python package translates with
`quarb.translate(source, "jq")`. The crate builds two tools of its
own, `jq2quarb` and `quarb2jq`: `cargo install quarb-jq`. In Rust
the functions are `quarb_jq::translate`, `translate_lenient`,
`translate_nodes` and `export`, on
[docs.rs](https://docs.rs/quarb-jq).

More in [Quarb for jq Users](https://quarb.org/guides/jq.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
