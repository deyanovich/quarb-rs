# quarb-xpath

The XPath bridge of [Quarb](https://quarb.org), one path language
over everything tree-shaped. It translates an XPath 1.0 expression
into the Quarb query that answers the same, and a Quarb query back
into XPath. A construct with no exact counterpart is refused, and
the refusal names it.

```text
$ xpath2quarb '//shelf | //title | //author'
//(shelf || title || author)

$ qua --xpath 'count(//book)' library.xml
5

$ qua --xpath 'sum(//book/@pages)' library.xml
error SUM_NOT_TRANSLATED (xpath): sum: XPath's sum is NaN where an element holds no number, where Quarb's sum leaves it out. Or pass --lenient: qua man SUM_NOT_TRANSLATED

$ quarb2xpath '//book[::pages > 500]::id'
//book[@pages > 500]/@id
```

The file is at <https://data.quarb.org/guides/library.xml>.

What translates: the child, descendant, parent, ancestor, self and
attribute axes and the two sibling axes, a name or `*` as the node
test, and a closing `text()`. In a predicate, a number, `last()`
and a comparison of `position()`, a comparison over an attribute
or a path, a test that a node is there, `and`, `or`, `not()`,
`contains()` and `starts-with()`. At the top, `count()` and a
union of paths that differ in the name of their last step.

The `following` and `preceding` axes, `@*` and the node tests
`comment()` and `node()` are refused, and so is a path that does
not start at the root. `--lenient` takes the nearest form where
there is one and warns of each place where the answer can differ.
Where an exact translation is known to part from XPath on some
documents, a note on standard error says where.

## Where it is used

`qua`, the command-line tool, takes an XPath expression with
`--xpath`: `cargo install qua`. The Python package translates with
`quarb.translate(source, "xpath")`. The crate builds two tools of
its own, `xpath2quarb` and `quarb2xpath`:
`cargo install quarb-xpath`. In Rust the functions are
`quarb_xpath::translate`, `translate_lenient` and `export`, on
[docs.rs](https://docs.rs/quarb-xpath).

More in [Quarb for XPath Users](https://quarb.org/guides/xpath.html).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
