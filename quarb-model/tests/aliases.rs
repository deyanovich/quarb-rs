//! `alias` statements: other spellings a name or a trait answers
//! to — a way in, never a way out.
use quarb_model::{ModelAdapter, parse_model};

const DOC: &str = r##"<!doctype html><html><head><title>T</title>
<meta name="keywords" content="Execution Model, BeautifulSoup">
<meta property="article:section" content="Guides">
<link rel="canonical" href="https://example.org/t.html"></head>
<body><h1>T</h1><h2 id="a">A</h2><p>one</p><p>two</p></body></html>"##;

fn over(model: &str) -> ModelAdapter<quarb_text::TextModel> {
    ModelAdapter::new(quarb_text_html::parse(DOC), parse_model(model).unwrap())
}

fn values(a: &impl quarb::ArborAdapter, q: &str) -> Vec<String> {
    match quarb::run(q, a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|n| format!("{n:?}")).collect(),
    }
}

#[test]
fn a_name_alias_is_a_way_in() {
    let a = over("alias para paragraph;");
    assert_eq!(values(&a, "//para::"), vec!["one", "two"]);
    // Canonical spellings keep working; reflection stays canonical.
    assert_eq!(values(&a, "//paragraph::"), vec!["one", "two"]);
    assert_eq!(values(&a, "//para:name"), vec!["paragraph", "paragraph"]);
}

#[test]
fn a_substitution_alias_rewrites_canonical_names() {
    // Every node also answers to what the substitution produces
    // from its canonical name: `paragraph` → `p`, `section` → `s`.
    let a = over("alias s/^(.).*$/$1/;");
    assert_eq!(values(&a, "//p::"), vec!["one", "two"]);
    assert_eq!(values(&a, "//s::lemma"), vec!["T", "A"]);
    // /i compares the written form case-insensitively.
    let a = over("alias s/^(.).*$/$1/i;");
    assert_eq!(values(&a, "//P::"), vec!["one", "two"]);
}

#[test]
fn a_trait_alias_reaches_the_canonical_trait() {
    let a = over("alias <chunk> <block>;");
    assert_eq!(values(&a, "//paragraph<chunk>::"), vec!["one", "two"]);
    // A written trait that no alias admits still misses.
    assert!(values(&a, "//paragraph<lump>::").is_empty());
}

#[test]
fn a_trait_substitution_with_i_accepts_any_case() {
    // The page's tags are `tag:Execution-Model` and
    // `tag:BeautifulSoup`; stripping the namespace under /i lets
    // `<beautifulsoup>` reach them, and `<tag:BeautifulSoup>`
    // stays a way in too.
    let a = over("alias <s/^tag://i>;");
    use quarb::ArborAdapter;
    let root = a.root();
    assert!(a.has_trait(root, "beautifulsoup"));
    assert!(a.has_trait(root, "BEAUTIFULSOUP"));
    assert!(a.has_trait(root, "tag:BeautifulSoup"));
    assert!(!a.has_trait(root, "category:guides"));
    assert!(a.has_trait(root, "category:Guides"));
    // Without /i the case must match.
    let a = over("alias <s/^tag://>;");
    assert!(a.has_trait(a.root(), "BeautifulSoup"));
    assert!(!a.has_trait(a.root(), "beautifulsoup"));
}

#[test]
fn alias_statements_are_checked_at_parse_time() {
    assert!(parse_model("alias s/(/x/;").is_err());
    assert!(parse_model("alias s/a/b/q;").is_err());
    assert!(parse_model("alias lonely;").is_err());
    // A trait alias brackets both spellings.
    assert!(parse_model("alias <chunk> block;").is_err());
    assert!(parse_model("alias <chunk> <block>;").is_ok());
}

/// The kind stays the adapter's word (spec: Traits): an aliased
/// node's traits are the source's, then the role's, then the
/// model's declared ones in declaration order.
#[test]
fn the_kind_leads_and_declared_traits_follow() {
    let a = over(
        "node /lib/para: //paragraph;\ntrait <first>: [:: = \"one\"];\ntrait <short>: [:: = \"one\" || :: = \"two\"];",
    );
    assert_eq!(
        values(&a, "/lib/para[1] | :traits"),
        vec!["paragraph, block, para, first, short"]
    );
    assert_eq!(values(&a, "/lib/para[1] | :kind"), vec!["paragraph"]);
    assert_eq!(
        values(&a, "/lib/para[2] | :traits"),
        vec!["paragraph, block, para, short"]
    );
    // the source itself: its traits, then the declared
    assert_eq!(
        values(&a, "//paragraph[1] | :traits"),
        vec!["paragraph, block, first, short"]
    );
}

/// A source prunes a deep walk by the names it gave its own nodes
/// (the text level: a scheme stands outside the tree, so no node of
/// its name stands below any other). An alias reaches those nodes
/// under another spelling, and the spelling may be a word the source
/// prunes by: the walk is kept whole for it.
#[test]
fn an_alias_spelled_as_the_sources_own_word_keeps_the_walk() {
    use quarb::ArborAdapter;
    use quarb_text::Block;
    let text = || {
        quarb_text::TextModel::build(vec![
            Block::Heading {
                level: 1,
                lemma: "Ships".into(),
            },
            Block::Paragraph { text: "one".into() },
            Block::Milestone {
                scheme: "page".into(),
                value: "2".into(),
                at: 0,
                genoses: Vec::new(),
            },
            Block::Paragraph { text: "two".into() },
        ])
    };
    // the source alone: its scheme stands outside the tree, and no
    // node of that name below a node of it
    let alone = text();
    assert_eq!(values(&alone, "*//page/*::value"), ["2"]);
    assert_eq!(values(&alone, "//page @| count"), ["0"]);
    assert!(!alone.may_hold_below(alone.root(), Some("page"), &[]));
    assert!(alone.may_hold_below(alone.root(), Some("paragraph"), &[]));
    assert!(alone.may_hold_below(alone.root(), None, &["scheme"]));
    // under the alias the paragraphs answer to the word, below their
    // section too
    let a = ModelAdapter::new(text(), parse_model("alias page paragraph;").unwrap());
    assert_eq!(values(&a, "//page::"), ["one", "two"]);
    // (and the search of the whole arbor reaches them with the one
    // the source names so)
    assert_eq!(
        values(&a, "*//page:name"),
        ["paragraph", "paragraph", "page"]
    );
}
