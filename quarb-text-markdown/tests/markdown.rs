//! End-to-end tests: queries run through the engine against a
//! Markdown document lowered to the text level natively (no HTML
//! round-trip).

use quarb_text::TextModel;

const DOC: &str = "Preamble.

# Guide

Intro paragraph with *emphasis* and `code`.

## Usage

> Quoted wisdom.

- alpha
- beta
  - beta-child

3. third
4. fourth

```rust
fn main() {}
```

| Name | Role |
| ---- | ---- |
| Alice | captain |
| Bob | |

Text after.
";

fn model() -> TextModel {
    quarb_text_markdown::parse(DOC)
}

fn values(query: &str) -> Vec<String> {
    let model = model();
    match quarb::run(query, &model).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    }
}

fn nodes(query: &str) -> Vec<String> {
    let model = model();
    let mut got: Vec<String> = match quarb::run(query, &model).unwrap() {
        quarb::QueryResult::Nodes(ns) => ns.into_iter().map(|n| model.locator(n)).collect(),
        quarb::QueryResult::Values(_) => panic!("expected nodes"),
    };
    got.sort();
    got
}

/// Heading levels come straight from the source; the section tree
/// derives; pre-heading content is root body.
#[test]
fn sections_derive() {
    assert_eq!(values("/paragraph::"), vec!["Preamble."]);
    assert_eq!(values("/section::lemma"), vec!["Guide"]);
    assert_eq!(values("/section/section::lemma"), vec!["Usage"]);
    assert_eq!(values("/section/section:::level"), vec!["2"]);
    // Everything after the h2 belongs to Usage — including the
    // trailing paragraph.
    assert!(
        values("/section/section::")
            .remove(0)
            .ends_with("Text after.")
    );
}

/// Inline markup flattens to its text.
#[test]
fn inline_flattens() {
    assert_eq!(
        values("/section/paragraph::"),
        vec!["Intro paragraph with emphasis and code."]
    );
}

/// A quote block mounts as a blockquote with paragraph children.
#[test]
fn blockquote() {
    assert_eq!(values("//blockquote/paragraph::"), vec!["Quoted wisdom."]);
}

/// Tight items carry their own text; nesting is real; the ordered
/// list keeps its source start.
#[test]
fn lists() {
    // Anchored under the section: the table's derived cell lists
    // sit deeper (under ordered items) and stay out of scope.
    assert_eq!(
        values("/section/section/unordered-list/unordered-item::"),
        vec!["alpha", "beta\nbeta-child"]
    );
    assert_eq!(
        nodes("//unordered-item/unordered-list/unordered-item").len(),
        1
    );
    // The ol starts at 3; the table's rows follow at 1, 2.
    assert_eq!(values("//ordered-item::taxis"), vec!["3", "4", "1", "2"]);
}

/// A fenced block becomes verbatim with its fence language, kept
/// as authored.
#[test]
fn verbatim() {
    assert_eq!(values("//verbatim:::lang"), vec!["rust"]);
    assert_eq!(values("//verbatim::"), vec!["fn main() {}"]);
}

/// The pipe table denormalizes with its syntactic header row;
/// Bob's empty cell is skipped.
#[test]
fn table_denormalizes() {
    assert_eq!(nodes("//*<tabula>").len(), 1);
    assert_eq!(
        values("//*<tabula>//unordered-item::"),
        vec!["Name: Alice", "Role: captain", "Name: Bob"]
    );
}

/// The round trip: render the model to Markdown, re-parse it, and
/// the text-level reading is unchanged. The table is a table again:
/// it is written as a pipe table (until 0.76.0 as the nested list
/// it had become, and the `<tabula>` trait was lost on the way).
#[test]
fn markdown_round_trips() {
    use quarb::ArborAdapter as _;
    let m = model();
    let md = quarb_text::render_node(&m, m.root(), quarb_text::Render::Markdown);
    let m2 = quarb_text_markdown::parse(&md);
    for q in [
        "//section::lemma",
        "//paragraph::",
        "//ordered-item::taxis",
        "//unordered-item::",
        "//*<tabula> @| count",
        "//*<tabula>/*<row> @| count",
        "//*<cell>::lemma",
        "::",
    ] {
        let a = quarb::run(q, &m).unwrap();
        let b = quarb::run(q, &m2).unwrap();
        let show = |r: quarb::QueryResult| match r {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
            quarb::QueryResult::Nodes(_) => panic!("expected values"),
        };
        assert_eq!(show(a), show(b), "round trip diverged on {q}");
    }
}

/// The markdown footnote extension ([^name] callouts, [^name]:
/// bodies) lands in the shared apparatus: footnote-family nodes
/// both ends, clean prose, ->footnote edges (the note model's
/// markdown amendment).
#[test]
fn footnotes_join_the_apparatus() {
    let m = quarb_text_markdown::parse(
        "# The war\n\nThe emus advanced.[^count] They kept coming.\n\n\
         [^count]: Twenty thousand of them.\n",
    );
    let q = |q: &str| -> Vec<String> {
        match quarb::run(q, &m).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
            quarb::QueryResult::Nodes(ns) => ns.iter().map(|n| m.locator(*n)).collect(),
        }
    };
    // (a note is one node, its body; the callout is the edge from
    // its paragraph)
    assert_eq!(q("*//footnote @| count"), ["1"]);
    assert_eq!(q("//*<deixis>->footnote::"), ["Twenty thousand of them."]);
    assert_eq!(
        q("//section/paragraph::"),
        ["The emus advanced. They kept coming."]
    );
    assert_eq!(
        q("*//*<note><-footnote::"),
        ["The emus advanced. They kept coming."]
    );
    assert_eq!(q("//*<undef-ref> @| count"), ["0"]);
}

/// A mark is filed on the block it stands in, and a callout at its
/// place there: the number of characters of the block's prose before
/// it, as a token's offsets and `substr` count (the user's words of
/// 2026-11-27: "The offset is necessary to show the exact location
/// within the line or paragraph, just make sure it is the same offset
/// that substr uses"). White space the reading folds is folded
/// before the count. Until then the Markdown reader kept no place,
/// and it emitted the marks of a tight list item and of a table cell
/// after the next paragraph or heading: a link in a list of links was
/// a child of the paragraph after the list.
#[test]
fn a_mark_is_filed_on_its_own_block_at_its_place() {
    let m = quarb_text_markdown::parse(
        "Ἐν ἀρχῇ  ἦν[^a] ὁ λόγος.\n\n\
         # Сон[^h] в руку\n\n\
         - [Iliad](https://example.org/iliad)\n\
         - Одиссея[^b]  тоже\n\n\
         | work | lines |\n|---|---|\n| Илиада[^c] | 15693 |\n\n\
         After.\n\n\
         [^a]: First.\n[^b]: Second.\n[^c]: Third.\n[^h]: Fourth.\n",
    );
    assert_eq!(
        on(
            &m,
            "//*<noteref> | .from(:name) | ->footnote | %(::onym; at = $-::at; $.from)"
        ),
        [
            r#"%(onym = "a"; at = 10; from = "paragraph")"#,
            r#"%(onym = "h"; at = 3; from = "section")"#,
            r#"%(onym = "b"; at = 7; from = "unordered-item")"#,
            r#"%(onym = "c"; at = 12; from = "unordered-item")"#,
        ]
    );
    // the prose before each, the offset handed to `substr`: a cell
    // reads with its column's name, and is counted so
    assert_eq!(
        on(
            &m,
            "//*<noteref> | .t(::) | ->footnote | .at($-::at) | $.t | substr(..($.at))"
        ),
        ["Ἐν ἀρχῇ ἦν", "Сон", "Одиссея", "work: Илиада"]
    );
    assert_eq!(
        on(&m, "//ref | %(::target; block = /..:name; text = /..::)"),
        [r#"%(target = "https://example.org/iliad"; block = "unordered-item"; text = "Iliad")"#]
    );
    // a callout in the last item of a document is the item's, not
    // its own note's
    let last = quarb_text_markdown::parse("Intro.\n\n- one\n- two[^1]\n\n[^1]: A note.\n");
    assert_eq!(
        on(
            &last,
            "//*<noteref> | .text(::) | ->footnote | %($.text; at = $-::at)"
        ),
        [r#"%(text = "two"; at = 3)"#]
    );
}

/// Under the corpus reading a word is one token. A list item and a
/// note body are blocks for the text they hold directly, and what
/// the blocks beneath them read is those blocks' to tokenize: an
/// item over a nested list, an item of paragraphs, a table's row.
/// (Each tokenized its whole flattened prose beside the blocks it
/// held: `- alpha` over `- beta`, `- gamma` was five tokens for three
/// words, and a table's words were tokens under the cells and again
/// under the row. Lang's and my finding of 2026-11-27, on 0.74.0
/// too.) The blocks' own `::` is the flattened prose of the subtree,
/// as before.
#[test]
fn a_word_is_one_token_under_an_item_that_holds_blocks() {
    let tokens = |md: &str, q: &str| {
        let mut m = quarb_text_markdown::parse(md);
        m.tokenize();
        on(&m, q)
    };
    const WORDS: &str = "//token | %(w = ::; n = :::n; at = :::at)";
    // an item over a nested list: its own word is its token, and
    // stands before the list as it reads
    let nested = "- alpha\n  - beta\n  - gamma\n- delta\n";
    assert_eq!(
        tokens(nested, WORDS),
        [
            r#"%(w = "alpha"; n = 1; at = 0)"#,
            r#"%(w = "beta"; n = 2; at = 0)"#,
            r#"%(w = "gamma"; n = 3; at = 0)"#,
            r#"%(w = "delta"; n = 4; at = 0)"#,
        ]
    );
    assert_eq!(
        tokens(nested, "//sentence::"),
        ["alpha", "beta", "gamma", "delta"]
    );
    assert_eq!(
        tokens(nested, "/unordered-list/unordered-item::"),
        ["alpha\nbeta\ngamma", "delta"]
    );
    // a table: the cells are the blocks, the row is none
    let table = "| work | lines |\n|---|---|\n| Iliad | 15693 |\n";
    assert_eq!(
        tokens(table, "//token::"),
        ["work", ":", "Iliad", "lines", ":", "15693"]
    );
    assert_eq!(tokens(table, "//ordered-item/sentence @| count"), ["0"]);
    assert_eq!(
        tokens(table, "//ordered-item::"),
        ["work: Iliad\nlines: 15693"]
    );
    // an item of paragraphs: the paragraphs are the blocks
    let loose = "- First para.\n\n  Second para.\n- Tight one.\n";
    assert_eq!(tokens(loose, "//token @| count"), ["9"]);
    assert_eq!(tokens(loose, "//unordered-item/sentence @| count"), ["0"]);
    assert_eq!(
        tokens(loose, "//paragraph/sentence::"),
        ["First para.", "Second para.", "Tight one."]
    );
}

#[test]
fn pandoc_bracketed_citations() {
    let model = quarb_text_markdown::parse(
        "The classic treatment [@knuth84] holds; compare\n\
         [see @lamport94, pp. 3-5; -@knuth84].\n\n\
         Mail [x@y.com] or ping @someone about it.\n",
    );
    let vals = |q: &str| -> Vec<String> {
        match quarb::run(q, &model).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
            quarb::QueryResult::Nodes(ns) => ns.iter().map(|n| format!("{n:?}")).collect(),
        }
    };
    // Every bracketed @key is a cit mark — the locator, prefix,
    // and author-suppressed forms included; keys repeat as cited.
    assert_eq!(vals("//cit::target"), ["knuth84", "lamport94", "knuth84"]);
    // The bare narrative @key is deliberately not read: an email
    // in brackets and an @mention stay prose.
    assert_eq!(vals("//cit @| count"), ["3"]);
    // The suffix after a key is its locator; a prefix is prose.
    assert_eq!(vals("//cit[::locator]::locator"), ["pp. 3-5"]);
    assert_eq!(vals("//cit[!::locator] @| count"), ["2"]);
    // The bracket text stays in the prose as authored.
    assert_eq!(
        vals("//paragraph[2]::"),
        ["Mail [x@y.com] or ping @someone about it."]
    );
}

/// A heading is a link's landing place by the identifier pandoc
/// derives from its text: an internal `#fragment` link resolves in
/// the Markdown as it does in the rendered HTML, and only a link
/// to no heading is `<dangling>`.
#[test]
fn headings_bear_pandoc_identifiers() {
    let md = "# 1. Intro: A/B test\n\n## Notes\n\ntext\n\n## Notes\n\n## 2024\n\n\
              ## Custom {#my-id}\n\n\
              [a](#intro-ab-test) [b](#notes) [c](#notes-1) [d](#section) \
              [e](#my-id) [f](#custom)\n";
    let m = quarb_text_markdown::parse(md);
    let values = |q: &str| -> Vec<String> {
        match quarb::run(q, &m).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
            _ => panic!("expected values"),
        }
    };
    assert_eq!(values("//ref<undef-ref>::target"), ["#custom"]);
    assert_eq!(
        values("//ref->*::lemma"),
        ["1. Intro: A/B test", "Notes", "Notes", "2024", "Custom"]
    );
}

/// The values a query answers on `model`.
fn on(model: &TextModel, query: &str) -> Vec<String> {
    match quarb::run(query, model).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(ns) => ns
            .iter()
            .map(|n| quarb::ArborAdapter::name(model, *n).unwrap_or_default())
            .collect(),
    }
}

/// A YAML header (a note's front matter) is what the document
/// declares about itself, as an HTML head is (approved 2026-11-13):
/// the curated core as properties of the document node, every key
/// under its own name with its YAML type, the tags as traits; and
/// no part of the text. It read as a rule and a heading.
#[test]
fn a_yaml_header_is_the_documents_declared_identity() {
    let m = quarb_text_markdown::parse(
        "---\n\
         title: The Iliad\n\
         author: Homer\n\
         description: The wrath of Achilles, in twenty-four books.\n\
         tags: [epic, greek]\n\
         category: poetry\n\
         date: 2026-03-01\n\
         updated: 2026-03-18T21:40:00Z\n\
         books: 24\n\
         aliases:\n  - Ilias\n  - Song of Ilium\n\
         edition:\n  editor: Monro and Allen\n  year: 1920\n\
         draft: false\n\
         ---\n\n\
         # Book I\n\nSing, goddess, the wrath of Achilles.\n",
    );
    // the curated core
    assert_eq!(on(&m, "^::title"), ["The Iliad"]);
    assert_eq!(on(&m, "^::author"), ["Homer"]);
    assert_eq!(
        on(&m, "^::description"),
        ["The wrath of Achilles, in twenty-four books."]
    );
    assert_eq!(on(&m, "^ | %(::tags)"), [r#"%(tags = @("epic"; "greek"))"#]);
    assert_eq!(on(&m, "^::category"), ["poetry"]);
    assert_eq!(on(&m, "^::published"), ["2026-03-01"]);
    assert_eq!(on(&m, "^::modified"), ["2026-03-18T21:40:00Z"]);
    // instants, so a date compares on the timeline
    assert_eq!(
        on(&m, "^ | [::published > 2026-02-01] | ::title"),
        ["The Iliad"]
    );
    assert_eq!(on(&m, "^ | [::published > 2026-04-01] | ::title"), [""; 0]);
    // the tags and the category as traits
    assert_eq!(
        on(&m, "^ | %(:traits)"),
        [r#"%(traits = @("document"; "tag:epic"; "tag:greek"; "category:poetry"))"#]
    );
    // the lossless layer: `::head`, the record of every key, its
    // type kept (ruling 2026-11-14); a field heads an expression
    // and ends a path
    assert_eq!(on(&m, "::head:title"), ["The Iliad"]);
    assert_eq!(on(&m, "^ | ::head:books + 1"), ["25"]);
    assert_eq!(
        on(&m, "^ | %(::head:aliases)"),
        [r#"%(aliases = @("Ilias"; "Song of Ilium"))"#]
    );
    assert_eq!(
        on(&m, "::head:edition"),
        [r#"%(editor = "Monro and Allen"; year = 1920)"#]
    );
    assert_eq!(on(&m, "::head:edition:year"), ["1920"]);
    assert_eq!(on(&m, "^::head:draft"), ["false"]);
    // the date as the author wrote it, a text
    assert_eq!(on(&m, "^::head:date"), ["2026-03-01"]);
    // three colons are the reader's own facts again: a declared
    // name there answers nothing
    assert_eq!(on(&m, "^:::title"), [""]);
    // no part of the text
    assert_eq!(on(&m, "//section::lemma"), ["Book I"]);
    assert_eq!(on(&m, "/* | :name"), ["section"]);
    assert_eq!(
        on(&m, "//paragraph::"),
        ["Sing, goddess, the wrath of Achilles."]
    );
}

/// The conventions the curated core reads, and what it leaves to
/// the lossless layer.
#[test]
fn a_headers_curated_core_reads_the_shared_conventions() {
    // tags as one text split at commas; keywords too; several
    // authors joined; one category out of `categories`
    let m = quarb_text_markdown::parse(
        "---\ntags: epic, travel\nkeywords: [sea, Epic]\nauthor: [Homer, Butler]\n\
         categories: [poetry]\ncreated: 2026-03-09\nlastmod: 2026-03-10\n---\nText.\n",
    );
    assert_eq!(
        on(&m, "^ | %(::tags)"),
        [r#"%(tags = @("epic"; "travel"; "sea"))"#]
    );
    assert_eq!(on(&m, "^::author"), ["Homer, Butler"]);
    assert_eq!(on(&m, "^::category"), ["poetry"]);
    assert_eq!(on(&m, "^::published"), ["2026-03-09"]);
    assert_eq!(on(&m, "^::modified"), ["2026-03-10"]);
    // Jekyll's `published: false` is no date; several categories
    // are no one category; a title of another type is no title
    let m = quarb_text_markdown::parse(
        "---\npublished: false\ncategories: [poetry, war]\ntitle: [a, b]\ndate: next week\n---\nText.\n",
    );
    assert_eq!(
        on(&m, "^ | %(::published; ::category; ::title)"),
        ["%(published = null; category = null; title = null)"]
    );
    assert_eq!(on(&m, "^ | ::head:published"), ["false"]);
    assert_eq!(
        on(&m, "^ | %(::head:categories)"),
        [r#"%(categories = @("poetry"; "war"))"#]
    );
    // no header: nothing declared, and a rule is a rule
    let m = quarb_text_markdown::parse("---\n\nA paragraph.\n\n---\n\nAnother.\n");
    assert_eq!(on(&m, "^ | %(::title)"), ["%(title = null)"]);
    assert_eq!(on(&m, "//paragraph::"), ["A paragraph.", "Another."]);
}

/// A callout that is a block by itself, a paragraph that holds
/// nothing else, stands in no block (the user's ruling of 2026-11-27,
/// to lang's recommendation, in the Readings' words: "it is read as
/// closing the block before it, so its edge leaves that block's last
/// token, or the block where the reading holds no tokens, and its at
/// is the length of the block's prose. Where no block precedes it,
/// the edge leaves the document."). Before the ruling it was filed on
/// the flow block before with no place, a table or a code block
/// between them passed over; before that it was handed the place 0
/// and read as standing before that block's first word.
#[test]
fn a_callout_alone_closes_the_block_before_it() {
    const EDGE: &str =
        "//*<noteref> | .from(:name) | .text(::) | ->footnote | %($.from; $.text; at = $-::at)";
    let both = |source: &str| {
        let text = quarb_text_markdown::parse(source);
        let mut tokens = quarb_text_markdown::parse(source);
        tokens.tokenize();
        (on(&text, EDGE), on(&tokens, EDGE))
    };
    let one = |answer: &str| vec![answer.to_string()];
    // between two paragraphs
    let source = "First paragraph ends here.\n\n[^1]\n\nSecond paragraph starts here.\n\n\
                  [^1]: A note between the blocks.\n";
    assert_eq!(
        both(source),
        (
            one(r#"%(from = "paragraph"; text = "First paragraph ends here."; at = 26)"#),
            one(r#"%(from = "token"; text = "."; at = 26)"#)
        )
    );
    // (the paragraph that holds nothing else is not made; the prose
    // before the callout is the whole block)
    let m = quarb_text_markdown::parse(source);
    assert_eq!(on(&m, "//paragraph @| count"), ["2"]);
    assert_eq!(
        on(
            &m,
            "//*<noteref> | .t(::) | ->footnote | .at($-::at) | $.t | substr(..($.at))"
        ),
        ["First paragraph ends here."]
    );
    // it reads as the callout that closes its paragraph does
    let closing = "First paragraph ends here.[^1]\n\nSecond.\n\n[^1]: A note.\n";
    assert_eq!(
        both(closing),
        (
            one(r#"%(from = "paragraph"; text = "First paragraph ends here."; at = 26)"#),
            one(r#"%(from = "token"; text = "."; at = 26)"#)
        )
    );
    // after a heading: the heading's own text
    assert_eq!(
        both("# Catalogue of ships\n\n[^1]\n\nFirst paragraph.\n\n[^1]: A note.\n"),
        (
            one(r#"%(from = "section"; text = "Catalogue of ships
First paragraph."; at = 18)"#),
            one(r#"%(from = "token"; text = "ships"; at = 18)"#)
        )
    );
    // after a list: its last item
    assert_eq!(
        both(
            "First paragraph.\n\n- Ajax\n- Achilles the swift\n\n[^1]\n\nLast.\n\n[^1]: A note.\n"
        ),
        (
            one(r#"%(from = "unordered-item"; text = "Achilles the swift"; at = 18)"#),
            one(r#"%(from = "token"; text = "swift"; at = 18)"#)
        )
    );
    // after a table, after a code block: that block, never the
    // paragraph before it
    assert_eq!(
        both(
            "First paragraph.\n\n| who | ships |\n|---|---|\n| Ajax | twelve |\n\n[^1]\n\nLast.\n\n\
             [^1]: A note.\n"
        ),
        (
            one(r#"%(from = "ordered-list"; text = "who: Ajax
ships: twelve"; at = 23)"#),
            one(r#"%(from = "token"; text = "twelve"; at = 23)"#)
        )
    );
    assert_eq!(
        both("First paragraph.\n\n```\nships = 12\n```\n\n[^1]\n\nLast.\n\n[^1]: A note.\n"),
        (
            one(r#"%(from = "verbatim"; text = "ships = 12"; at = 10)"#),
            one(r#"%(from = "verbatim"; text = "ships = 12"; at = 10)"#)
        )
    );
    // inside an item, after its text: the paragraph before it there
    assert_eq!(
        both("First paragraph.\n\n- Ajax\n\n  [^1]\n\n- Achilles\n\n[^1]: A note.\n"),
        (
            one(r#"%(from = "paragraph"; text = "Ajax"; at = 4)"#),
            one(r#"%(from = "token"; text = "Ajax"; at = 4)"#)
        )
    );
    // where no block precedes it, the edge leaves the document
    let m = quarb_text_markdown::parse("[^1]\n\nFirst paragraph.\n\n[^1]: A note.\n");
    assert_eq!(on(&m, EDGE), Vec::<String>::new());
    assert_eq!(
        on(&m, "^ | ->footnote | %(t = ::; at = $-::at)"),
        [r#"%(t = "A note."; at = null)"#]
    );
}

/// A callout is never filed on a neighbouring block (the user's word
/// of 2026-11-27, "Perhaps that should be a general rule", written by
/// lang as: "the edge leaves the node the callout stands in, or a
/// token of it, and never a neighbouring block"). A heading inside a
/// quotation or a list item is a paragraph of it, and its callout
/// stands in that paragraph at its place: it was filed on the block
/// BEFORE the quotation, its place read there (under a reading with
/// tokens the edge left that block's first word). A list item that
/// holds a callout alone is the callout's block, with no place: the
/// callout waited for the next text and was filed on the item after.
#[test]
fn a_callout_is_never_filed_on_a_neighbouring_block() {
    const EDGE: &str =
        "//*<noteref> | .from(:name) | .text(::) | ->footnote | %($.from; $.text; at = $-::at)";
    for source in [
        "First paragraph.\n\n> ## Catalogue[^1]\n>\n> Quoted text.\n\n[^1]: A note.\n",
        "First paragraph.\n\n- ## Catalogue[^1]\n\n  Item text.\n\n[^1]: A note.\n",
    ] {
        let m = quarb_text_markdown::parse(source);
        assert_eq!(
            on(&m, EDGE),
            [r#"%(from = "paragraph"; text = "Catalogue"; at = 9)"#],
            "{source}"
        );
        let mut m = quarb_text_markdown::parse(source);
        m.tokenize();
        assert_eq!(
            on(&m, EDGE),
            [r#"%(from = "token"; text = "Catalogue"; at = 9)"#],
            "{source}"
        );
    }
    // the heading's own link lands on it
    let m = quarb_text_markdown::parse(
        "First paragraph, see [the list](#catalogue).\n\n> ## Catalogue\n>\n> Quoted text.\n",
    );
    assert_eq!(on(&m, "//ref-->::"), ["Catalogue"]);
    // an item that holds a callout alone
    let source = "First paragraph.\n\n- [^1]\n- Ajax\n\n[^1]: A note alone in an item.\n";
    let m = quarb_text_markdown::parse(source);
    assert_eq!(
        on(&m, EDGE),
        [r#"%(from = "unordered-item"; text = ""; at = null)"#]
    );
    assert_eq!(on(&m, "//unordered-item<noteref>:index"), ["1"]);
    let mut m = quarb_text_markdown::parse(source);
    m.tokenize();
    assert_eq!(
        on(&m, EDGE),
        [r#"%(from = "unordered-item"; text = ""; at = null)"#]
    );
}

/// `:::offset` on a node and `$-::offset` on a callout's edge: the
/// byte of the source each starts at (the user's words of 2026-11-27:
/// "We should have adapters provide ::offset where possible, if not,
/// ::offset is null"; "if this is an adapter-provided thing, then
/// it's :::offset"; "both have their place, $-::offset and
/// //node:::offset"; "I would use the absolute callout's position in
/// the file for $-::offset ... we have $-::at for the
/// block-relative"). The parser's own positions, counted past a
/// header; a table's rows and a token know none.
#[test]
fn a_node_says_where_it_starts_in_the_source() {
    let source = "---\ntitle: The Iliad\n---\n\n# Book One\n\nSing, goddess[^1], the wrath.\n\n\
                  > Quoted text.\n\n- Ajax\n- Achilles[^2]\n\n```\ncode\n```\n\n\
                  | a | b |\n|---|---|\n| 1 | 2 |\n\n\
                  [^1]: The Muse.\n[^2]: The son of Peleus.\n";
    let at = |needle: &str| source.find(needle).unwrap();
    let m = quarb_text_markdown::parse(source);
    let offset = |query: &str| on(&m, &format!("{query} | %(o = :::offset)"));
    let says = |n: usize| vec![format!("%(o = {n})")];
    assert_eq!(offset("//section"), says(at("# Book One")));
    assert_eq!(offset("/section/paragraph"), says(at("Sing, goddess")));
    assert_eq!(offset("//blockquote"), says(at("> Quoted")));
    assert_eq!(offset("//blockquote/paragraph"), says(at("Quoted text.")));
    assert_eq!(offset("//unordered-list[1]"), says(at("- Ajax")));
    assert_eq!(
        offset("//unordered-list[1]/unordered-item[2]"),
        says(at("- Achilles"))
    );
    assert_eq!(offset("//verbatim"), says(at("```\ncode")));
    assert_eq!(offset("//*<tabula>"), says(at("| a | b |")));
    assert_eq!(offset("*//footnote[1]"), says(at("[^1]: The Muse.")));
    // the document and a table's rows know no place
    assert_eq!(offset("^"), ["%(o = null)"]);
    assert_eq!(offset("//*<tabula>/*[1]"), ["%(o = null)"]);
    // a callout's edge: its place in the block, and in the source
    assert_eq!(
        on(
            &m,
            "//*<noteref> | ->footnote | %(::onym; at = $-::at; off = $-::offset)"
        ),
        [
            format!(r#"%(onym = "1"; at = 13; off = {})"#, at("[^1],")),
            format!(r#"%(onym = "2"; at = 8; off = {})"#, at("[^2]\n")),
        ]
    );
    // the bytes between two places are the source's own
    assert_eq!(
        &source[at("# Book One")..at("Sing, goddess")],
        "# Book One\n\n"
    );
    // a section lists the descriptor it answers
    assert_eq!(on(&m, "//section | :meta"), ["level, offset"]);
    // a token knows no place in the source
    let mut m = quarb_text_markdown::parse(source);
    m.tokenize();
    assert_eq!(
        on(&m, r#"//token[:: = "Sing"] | %(o = :::offset)"#),
        ["%(o = null)"]
    );
    // the text read past a byte-order mark; and a text that is not
    // the file's bytes
    m.set_source_base(3);
    assert_eq!(
        on(&m, "//section | %(o = :::offset)"),
        [format!("%(o = {})", at("# Book One") + 3)]
    );
    m.forget_source_offsets();
    assert_eq!(on(&m, "//section | %(o = :::offset)"), ["%(o = null)"]);
    assert_eq!(
        on(
            &m,
            "//*<noteref> | ->footnote | %(off = $-::offset) @| unique"
        ),
        ["%(off = null)"]
    );
}

/// A note's body is an aside in the stream: a callout alone after a
/// note's definition closes the block of the TEXT before it, as it
/// does with no definition between. (It closed the note's own
/// paragraph: the edge left the first note for the second.)
#[test]
fn a_callout_alone_after_a_notes_body_closes_the_text_before_it() {
    const EDGE: &str = "//*[->footnote] | .from(:name) | .text(::) | ->footnote \
                        | %($.from; $.text; to = ::; at = $-::at)";
    let source = "First paragraph.[^1]\n\n[^1]: The note.\n\n[^2]\n\nSecond.\n\n[^2]: Another.\n";
    let text = quarb_text_markdown::parse(source);
    assert_eq!(
        on(&text, EDGE),
        [
            r#"%(from = "paragraph"; text = "First paragraph."; to = "The note."; at = 16)"#,
            r#"%(from = "paragraph"; text = "First paragraph."; to = "Another."; at = 16)"#,
        ]
    );
    assert_eq!(on(&text, "*//footnote//*[->footnote] @| count"), ["0"]);
    let mut tokens = quarb_text_markdown::parse(source);
    tokens.tokenize();
    assert_eq!(
        on(&tokens, EDGE),
        [
            r#"%(from = "token"; text = "."; to = "The note."; at = 16)"#,
            r#"%(from = "token"; text = "."; to = "Another."; at = 16)"#,
        ]
    );
    assert_eq!(on(&tokens, "*//footnote//*[->footnote] @| count"), ["0"]);
}

/// A line break written as markup in a pipe table's cell is a space
/// (the Readings: "a line break and the break between two blocks of
/// a cell a space"), in each of its spellings. It was dropped, and
/// the words beside it read as one. Another raw element in a cell is
/// dropped as before, and so is the break in a paragraph, whose
/// reading is a question with the user.
#[test]
fn a_line_break_element_in_a_cell_is_a_space() {
    let table = "| name | note |\n|---|---|\n\
        | Homer | The Iliad<br>The Odyssey |\n\
        | Virgil | The Eclogues<br/>The Georgics<BR />The Aeneid |\n\
        | Goethe | Faust <b>I</b>and II |\n\nOne<br>two.\n";
    let m = quarb_text_markdown::parse(table);
    assert_eq!(
        on(&m, "//*<tabula> | # | :note"),
        ["The Iliad The Odyssey, The Eclogues The Georgics The Aeneid, Faust Iand II"]
    );
    assert_eq!(on(&m, "//paragraph::"), ["Onetwo."]);
}
