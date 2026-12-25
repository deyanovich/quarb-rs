# quarb-text-latex

The text adapter for LaTeX of [Quarb](https://quarb.org), one path
language over everything tree-shaped. A `.tex` source is read as
the document it declares: the sectioning commands open sections
that hold their bodies, and under them stand paragraphs,
quotations, lists, verse and notes. A citation, a reference and an
index entry are nodes of the text.

```text
$ qua '//cit::target @| unique' text:paper.tex
twain1876
twain1884
herodotus
alighieri1791
tolstoy1869
twain1883

$ qua '//cit[::target = "alighieri1791"]
  | %(section = \\section::lemma;
      opens = (\paragraph:: | substr(1..50)))' text:paper.tex
%(section = "Precedents"; opens = "The device is older than the novel. Herodotus lets")
```

The file is at <https://data.quarb.org/recipes/paper.tex>. In the
second query `\\section` and `\paragraph` are steps up the tree,
from a citation to the section and the paragraph that hold it.

The prefix `text:` before a `.tex` file asks for this reading. The
commands from `\part` to `\subsubsection` are sections, and
`::level` keeps a command's rank, 1 to 5. `\footnote` and
`\endnote` are notes outside the tree, each reached by an edge
from its paragraph. `\cite` is a `cit` mark with its key as
`::target`, `\ref` a `ref`, `\index` an `index-mark`, and a
`\label` after a sectioning command the section's `::onym`. The
environments `quote`, `itemize`, `enumerate` and `verbatim` are a
quotation, the two kinds of list and a verbatim block, and `verse`
is poetry in stanzas and lines. `\title` and `\author` are the
document's `::title` and `::author`. A `tabular` is a table, and
so are `tabular*`, `tabularx`, `tabulary` and `longtable`. Its
header is the rows above the first full rule that stands between
two rows, or the rows a mark declares: a `longtable`'s
`\endfirsthead` or `\endhead`, or tagpdf's `table/header-rows`.
With neither the table has no header. A `table` float is read
through: its `\caption` is the `::lemma` of each table in it and
its `\label` the `::onym` of the first. In a float that holds no
table the caption is a paragraph. `\multicolumn` and `\multirow`
are cells that span. A `figure` is skipped, and `\input` is not
followed: one file is one document.

## Where it is used

`qua`, the command-line tool, mounts a `.tex` file under `text:`
through this crate: `cargo install qua`. So does the session
`quai`. In Rust the entry is `quarb_text_latex::parse`, which
returns the `TextModel` of `quarb-text`, on
[docs.rs](https://docs.rs/quarb-text-latex).

More in [Quarb for Text](https://quarb.org/guides/text.html#sec:formats).

## License

Dual-licensed under either of [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option.
