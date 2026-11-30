//! The koine reading end to end: a litogramma-style document
//! lowered to the text level answers the same queries as every
//! other text-level mount — sections, apparatus, prose, lists,
//! quotes.

use std::path::Path;

use quarb::QueryResult;
use quarb_text_koine::{KoineError, parse_str};

/// The answers of a query. `SPEECH` and `SPOKEN` in its text stand
/// for the drama block's name and the trait of the speaker's words,
/// which the model names once each ([`quarb_text::SPEECH`],
/// [`quarb_text::SPOKEN`]): a test does not spell them.
fn values(model: &quarb_text::TextModel, q: &str) -> Vec<String> {
    let q = &q
        .replace("SPEECH", quarb_text::SPEECH)
        .replace("SPOKEN", quarb_text::SPOKEN);
    match quarb::run(q, model).unwrap() {
        QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| model.locator(*n)).collect(),
    }
}

const DOC: &str = "\
@@@!koine

@#() The war
The emus @/advanced/@ on the wheat districts.@^(n1) See @>(second).

@##() First attempt
The Lewis gun jammed at Campion.

@\"
They can face machine guns.
\"@ An observer

@--
@-
alpha
-@
@-
beta
-@
--@
##@
#@(first)

@#() Second attempt
More prose here.
#@(second)

@^
Twenty thousand of them.
^@(n1)
";

fn mount() -> quarb_text::TextModel {
    parse_str(DOC, Path::new(".")).unwrap()
}

#[test]
fn enclosing_headings_rebuild_their_nesting() {
    let m = mount();
    assert_eq!(
        values(&m, "//section::lemma"),
        ["The war", "First attempt", "Second attempt"]
    );
    assert_eq!(values(&m, "/section/section::lemma"), ["First attempt"]);
    assert_eq!(values(&m, "/section[1]/section:::level"), ["2"]);
}

#[test]
fn prose_reads_clean() {
    let m = mount();
    // emphasis unwraps, the deixis leaves no marker, the ref
    // keeps its key as written
    assert_eq!(
        values(&m, r#"//section[::lemma = "The war"]/paragraph[1]::"#),
        ["The emus advanced on the wheat districts. See second."]
    );
}

#[test]
fn the_apparatus_is_shared() {
    let m = mount();
    // (a note is one node, its body; its callout is the edge that
    // leads to it from the paragraph)
    assert_eq!(values(&m, "*//footnote @| count"), ["1"]);
    assert_eq!(values(&m, "//*<noteref> | :name"), ["paragraph"]);
    assert_eq!(
        values(&m, "//*<deixis>->footnote::"),
        ["Twenty thousand of them."]
    );
    assert_eq!(values(&m, "*//*<note>::onym"), ["n1"]);
    assert_eq!(
        values(&m, "*//*<note><-footnote::"),
        ["The emus advanced on the wheat districts. See second."]
    );
    assert_eq!(values(&m, "//*<undef-ref> @| count"), ["0"]);
}

#[test]
fn quotes_and_lists_map() {
    let m = mount();
    assert_eq!(values(&m, "//blockquote::hypograph"), ["An observer"]);
    assert_eq!(values(&m, "//unordered-item::"), ["alpha", "beta"]);
}

#[test]
fn a_dialektos_definition_refuses() {
    match parse_str("@@@!atrep\n", Path::new(".")) {
        Err(KoineError::NotADocument) => {}
        Err(other) => panic!("wrong error: {other}"),
        Ok(_) => panic!("expected a refusal"),
    }
}

/// A YAML header on the koine route: off before the import, which
/// read it as a rule and a heading, and on the document node as on
/// the text level.
#[test]
fn a_markdown_header_is_declared_identity_on_the_koine_route() {
    let m = quarb_text_koine::parse_markdown(
        "---\ntitle: The Iliad\nauthor: Homer\ntags: [epic, greek]\nbooks: 24\n\
         date: 2026-03-01\n---\n\n# Book I\n\nSing, goddess.\n",
    )
    .unwrap();
    assert_eq!(values(&m, "^::title"), ["The Iliad"]);
    assert_eq!(values(&m, "^::author"), ["Homer"]);
    assert_eq!(
        values(&m, "^ | %(::tags)"),
        [r#"%(tags = @("epic"; "greek"))"#]
    );
    assert_eq!(values(&m, "^::published"), ["2026-03-01"]);
    assert_eq!(values(&m, "^ | ::head:books"), ["24"]);
    assert_eq!(
        values(&m, "^ | %(:traits)"),
        [r#"%(traits = @("document"; "tag:epic"; "tag:greek"))"#]
    );
    assert_eq!(values(&m, "//section::lemma"), ["Book I"]);
    assert_eq!(values(&m, "//paragraph::"), ["Sing, goddess."]);
}

/// Markdown through atrep's endomorphosis: at-markdown's flat
/// heading endos carry their level in the name, flat item runs
/// wrap into lists, fence info strings become :::lang.
#[test]
fn markdown_imports_through_at_markdown() {
    let m = quarb_text_koine::parse_markdown(
        "# The war\n\nThe emus advanced.\n\n## First attempt\n\n\
         - alpha\n- beta\n\n```rust\nfn main() {}\n```\n",
    )
    .unwrap();
    assert_eq!(values(&m, "//section::lemma"), ["The war", "First attempt"]);
    assert_eq!(values(&m, "/section/section::lemma"), ["First attempt"]);
    assert_eq!(values(&m, "//unordered-item::"), ["alpha", "beta"]);
    assert_eq!(values(&m, "//verbatim:::lang"), ["rust"]);
    assert_eq!(values(&m, "//verbatim::"), ["fn main() {}"]);
}

/// HTML through atrep's endomorphosis: headings, paragraphs, and
/// real list containers arrive via at-html.
#[test]
fn html_imports_through_at_html() {
    let m = quarb_text_koine::parse_html(
        "<h1>The war</h1><p>The emus <em>advanced</em>.</p>\
         <ol><li>first</li><li>second</li></ol>",
    )
    .unwrap();
    assert_eq!(values(&m, "//section::lemma"), ["The war"]);
    assert_eq!(values(&m, "//section/paragraph::"), ["The emus advanced."]);
    assert_eq!(values(&m, "//ordered-item::"), ["first", "second"]);
}

/// reStructuredText through atrep's endomorphosis: rst declares
/// footnotes, and they land in the shared apparatus — callout,
/// body, edge, and the clean paragraph.
#[test]
fn rst_footnotes_join_the_apparatus() {
    let m = quarb_text_koine::parse_rst(
        "The war\n=======\n\nThe emus advanced. [#count]_\n\n\
         .. [#count] Twenty thousand of them.\n",
    )
    .unwrap();
    assert_eq!(values(&m, "//section::lemma"), ["The war"]);
    assert_eq!(
        values(&m, "//*<deixis>->footnote::"),
        ["Twenty thousand of them."]
    );
    assert_eq!(
        values(&m, "//section/paragraph[1]::"),
        ["The emus advanced."]
    );
    assert_eq!(values(&m, "//*<undef-ref> @| count"), ["0"]);
}

#[test]
fn refs_resolve_against_section_onyms() {
    let m = mount();
    // `@>(second)` mentions; `#@(second)` names its section —
    // the mention lands and projects as the target's lemma.
    assert_eq!(values(&m, "//ref::target"), ["second"]);
    assert_eq!(values(&m, "//ref--> ::lemma"), ["Second attempt"]);
    assert_eq!(values(&m, "//ref::"), ["Second attempt"]);
    assert_eq!(
        values(&m, r#"//section[::onym = "second"]<-- ::target"#),
        ["second"]
    );
}

/// XML identity is declared, not guessed: namespace first, then
/// DOCTYPE public id, then an unambiguous root; bare <article>
/// (JATS or DocBook 4) refuses.
#[test]
fn xml_identity_from_declarations() {
    use quarb_text_koine::detect_xml_kind as d;
    assert_eq!(
        d(r#"<TEI xmlns="http://www.tei-c.org/ns/1.0"/>"#),
        Some("tei")
    );
    assert_eq!(
        d(r#"<book xmlns="http://docbook.org/ns/docbook"/>"#),
        Some("docbook")
    );
    assert_eq!(
        d(r#"<osis xmlns="http://www.bibletechnologies.net/2003/OSIS/namespace"/>"#),
        Some("osis")
    );
    assert_eq!(
        d(r#"<!DOCTYPE article PUBLIC "-//NLM//DTD JATS (Z39.96) v1.2//EN" "x.dtd"><article/>"#),
        Some("jats")
    );
    assert_eq!(
        d(r#"<!DOCTYPE book PUBLIC "-//OASIS//DTD DocBook XML V4.5//EN" "x.dtd"><book/>"#),
        Some("docbook")
    );
    assert_eq!(d(r#"<usx version="3.0"/>"#), Some("usx"));
    assert_eq!(d("<TEI/>"), Some("tei"));
    // undeclared <article>: ambiguous
    assert_eq!(d("<article><front/></article>"), None);
}

/// TEI end to end by its declared namespace: divs with heads
/// become the outline through at-tei's vocabulary.
#[test]
fn tei_imports_by_namespace() {
    let tei = r#"<TEI xmlns="http://www.tei-c.org/ns/1.0">
<text><body>
<div type="chapter"><head>The war</head>
<p>The emus advanced on the wheat districts.</p>
<div type="section"><head>First attempt</head>
<p>The Lewis gun jammed.</p></div></div>
</body></text></TEI>"#;
    let kind = quarb_text_koine::detect_xml_kind(tei).unwrap();
    assert_eq!(kind, "tei");
    let m = quarb_text_koine::parse_xml_as(tei, kind).unwrap();
    assert_eq!(values(&m, "//section::lemma"), ["The war", "First attempt"]);
    assert_eq!(values(&m, "/section/section::lemma"), ["First attempt"]);
    assert_eq!(
        values(&m, r#"//section[::lemma = "First attempt"]/paragraph::"#),
        ["The Lewis gun jammed."]
    );
}

/// FictionBook 2 by its declared namespace (or its `FictionBook`
/// root): titled sections, epigraphs as quotation blocks with the
/// hypograph, poems as strophes of stichoi, notes as footnotes;
/// the description's title and author ride in as declared
/// identity (the literary reading keeps them as nodes).
#[test]
fn fictionbook_imports_by_namespace() {
    let fb2 = r##"<?xml version="1.0" encoding="UTF-8"?>
<FictionBook xmlns="http://www.gribuser.ru/xml/fictionbook/2.0" xmlns:l="http://www.w3.org/1999/xlink">
<description><title-info>
<author><first-name>Александр</first-name><last-name>Пушкин</last-name></author>
<book-title>Евгений Онегин</book-title>
</title-info></description>
<body>
<section><title><p>Глава первая</p></title>
<epigraph><p>И жить торопится, и чувствовать спешит.</p><text-author>Кн. Вяземский</text-author></epigraph>
<poem><stanza>
<v>«Мой дядя самых честных правил,</v>
<v>Когда не в шутку занемог,</v>
</stanza><stanza>
<v>Так думал молодой повеса,</v>
<v>Наследник всех своих родных.<a l:href="#n1" type="note">[1]</a></v>
</stanza></poem>
<p>Так <emphasis>начинается</emphasis> роман.</p>
</section>
</body>
<body name="notes"><section id="n1"><title><p>1</p></title><p>Писано в Бессарабии.</p></section></body>
</FictionBook>"##;
    assert_eq!(quarb_text_koine::detect_xml_kind(fb2), Some("fb2"));
    assert_eq!(
        quarb_text_koine::detect_xml_kind("<FictionBook><body/></FictionBook>"),
        Some("fb2")
    );
    let m = quarb_text_koine::parse_xml_as(fb2, "fb2").unwrap();
    assert_eq!(values(&m, "//section::title"), ["Глава первая"]);
    assert_eq!(values(&m, "//stanza @| count"), ["2"]);
    assert_eq!(values(&m, "//line @| count"), ["4"]);
    assert_eq!(
        values(&m, "//line[1]::"),
        ["«Мой дядя самых честных правил,"]
    );
    assert_eq!(values(&m, "//blockquote::hypograph"), ["Кн. Вяземский"]);
    // The note is one node, the body the importer appends at the
    // end; its callout is the edge that leads to it.
    assert_eq!(values(&m, "*//footnote::"), ["Писано в Бессарабии."]);
    // (the edge leaves the line the callout stands in, the fourth:
    // a line's marks were filed on the verse block, with the offsets
    // they had in their own lines)
    assert_eq!(values(&m, "//poetry->footnote @| count"), ["0"]);
    assert_eq!(values(&m, "//line[4]->footnote @| count"), ["1"]);
    assert_eq!(values(&m, "//line[..3]->footnote @| count"), ["0"]);
    // the literary reading keeps the inline emphasis and the identity
    let l = quarb_text_koine::parse_lit_xml_as(fb2, "fb2").unwrap();
    assert_eq!(values(&l, "*//emphasis::"), ["начинается"]);
    // the description is what the book declares, not its text: no
    // title or author node of the header in either reading
    assert_eq!(values(&l, "//author @| count"), ["0"]);
    assert_eq!(
        values(&m, "//paragraph[:: = \"Евгений Онегин\"] @| count"),
        ["0"]
    );
    // it stands on the document node, as html's head does
    assert_eq!(values(&m, "^::head:title"), ["Евгений Онегин"]);
    assert_eq!(values(&m, "^::head:author"), ["Александр Пушкин"]);
    assert_eq!(values(&l, "^::head:title"), ["Евгений Онегин"]);
}

/// A TEI speech on the text level: a `<sp><speaker>` block is a
/// speech that holds its paragraphs, its printed speech prefix
/// its lemma, as under the literary reading (the user's ruling of
/// 2026-11-26; it was a paragraph with a lemma there); a
/// `<said who>` paragraph is a paragraph of the words alone — its
/// speaker is unseen metadata (at-aphanes), which the text level
/// leaves out and the literary reading keeps.
#[test]
fn tei_speech_on_the_text_level() {
    let tei = r##"<TEI xmlns="http://www.tei-c.org/ns/1.0">
<text><body>
<div type="chapter"><head>CHAPTER I</head>
<p><said who="#polly">“Tom!”</said></p>
<p>No answer.</p>
<sp who="#tom"><speaker>Tom</speaker><p>Nothing, aunt.</p></sp>
</div>
</body></text></TEI>"##;
    let m = quarb_text_koine::parse_xml_as(tei, "tei").unwrap();
    assert_eq!(values(&m, "//paragraph @| count"), ["3"]);
    assert_eq!(
        values(&m, "//paragraph::"),
        ["“Tom!”", "No answer.", "Nothing, aunt."]
    );
    assert_eq!(values(&m, "//SPEECH::lemma"), ["Tom"]);
    assert_eq!(values(&m, "//SPEECH/paragraph::"), ["Nothing, aunt."]);
    assert_eq!(values(&m, "//SPEECH::"), ["Nothing, aunt."]);
    assert_eq!(values(&m, "//paragraph[::lemma] @| count"), ["0"]);
    // The unseen key never leaks into the prose.
    assert_eq!(values(&m, r#"//paragraph[:: *= "polly"] @| count"#), ["0"]);
}

/// The literary reading (`lit:`): inline simmeres are nodes named
/// A block stage direction has no reading of its own, so its
/// paragraphs wear the sim as a trait: the inline form is a
/// `stage-direction` span, the block form a
/// `paragraph<stage-direction>` — the trait tells it from a
/// line's own paragraphs, in both sources.
#[test]
fn lit_block_stage_directions_wear_their_sim() {
    let atd = "\
@@@!litogramma

@#() Ревизор

@:# Явление I

@:[
Комната в доме городничего.
]:@

@: Городничий
Я пригласил вас, господа. @:( Садится. ):@

@:[
Все садятся.
]:@

Пренеприятное известие.
:@
#:@
#@
";
    let m = quarb_text_koine::parse_lit_str(atd, std::path::Path::new(".")).unwrap();
    assert_eq!(values(&m, "//paragraph<stage-direction> @| count"), ["2"]);
    // (the inline one is a span: outside the tree)
    assert_eq!(values(&m, "//stage-direction @| count"), ["0"]);
    assert_eq!(values(&m, "*//stage-direction @| count"), ["1"]);
    // the speech holds what the block holds: its two paragraphs
    // and the block direction between them
    assert_eq!(values(&m, "//SPEECH @| count"), ["1"]);
    assert_eq!(values(&m, "//paragraph @| count"), ["4"]);
    assert_eq!(
        values(&m, "//SPEECH/paragraph::"),
        [
            "Я пригласил вас, господа. Садится.",
            "Все садятся.",
            "Пренеприятное известие."
        ]
    );
    assert_eq!(
        values(&m, "//SPEECH/paragraph<stage-direction>::"),
        ["Все садятся."]
    );
    assert_eq!(
        values(&m, "//SPEECH/paragraph<!stage-direction>::"),
        [
            "Я пригласил вас, господа. Садится.",
            "Пренеприятное известие."
        ]
    );
    // the speaker's words wear their own trait, the direction inside
    // the speech does not
    assert_eq!(
        values(&m, "//SPEECH/*<SPOKEN>::"),
        [
            "Я пригласил вас, господа. Садится.",
            "Пренеприятное известие."
        ]
    );
    assert_eq!(values(&m, "//*<SPOKEN> @| count"), ["2"]);
    // The flattening reading wears no traits; the speech is the
    // same block there.
    let m = quarb_text_koine::parse_str(atd, std::path::Path::new(".")).unwrap();
    assert_eq!(values(&m, "//paragraph<stage-direction> @| count"), ["0"]);
    assert_eq!(values(&m, "//SPEECH::lemma"), ["Городничий"]);
    assert_eq!(values(&m, "//SPEECH/paragraph @| count"), ["3"]);

    let tei = r##"<TEI xmlns="http://www.tei-c.org/ns/1.0">
<text><body>
<div type="scene"><head>Явление I</head>
<stage>Комната в доме городничего.</stage>
<sp who="#городничий"><speaker>Городничий</speaker><p>Я пригласил вас, господа. <stage>Садится.</stage></p></sp>
<stage>Все садятся.</stage>
</div>
</body></text></TEI>"##;
    let m = quarb_text_koine::parse_lit_xml_as(tei, "tei").unwrap();
    assert_eq!(values(&m, "//paragraph<stage-direction> @| count"), ["2"]);
    // (the inline one is a span: outside the tree)
    assert_eq!(values(&m, "//stage-direction @| count"), ["0"]);
    assert_eq!(values(&m, "*//stage-direction @| count"), ["1"]);
    assert_eq!(
        values(&m, r#"//SPEECH[::lemma = "Городничий"] @| count"#),
        ["1"]
    );
}

/// The cast layer: a cast table declares characters
/// the source did not, annotates the word tokens its patterns
/// match with the character's id as their `prosopon`, and every
/// mention — a speech, a name span, a token — reaches its character
/// as `->character`, which lists its mentions back as `<-character`.
#[test]
fn lit_cast_layer() {
    let tei = r##"<TEI xmlns="http://www.tei-c.org/ns/1.0">
<text><body>
<div type="chapter"><head>CHAPTER I</head>
<p><said who="#polly">“Tom!”</said></p>
<p>No answer. Aunt <persName ref="#polly">Polly</persName> looked for Tom, and Tom's cousin Mary laughed.</p>
</div>
</body></text></TEI>"##;
    let mut m = quarb_text_koine::parse_lit_xml_as(tei, "tei").unwrap();
    m.tokenize_with(None);
    let row = |id: &str, name: &str, pat: &str| quarb_text::CastRow {
        id: id.to_string(),
        name: name.to_string(),
        pattern: Some(regex::Regex::new(pat).unwrap()),
        words: 1,
        fields: vec![
            ("name".to_string(), name.to_string()),
            ("role".to_string(), "x".to_string()),
        ],
    };
    m.apply_cast(&[
        row("tom", "Tom Sawyer", "^Tom"),
        row("polly", "Aunt Polly", "^Polly$"),
        row("mary", "Mary", "^Mary$"),
    ]);
    assert_eq!(values(&m, "//character @| count"), ["3"]);
    assert_eq!(
        values(&m, r#"//character[::onym = "tom"]::lemma"#),
        ["Tom Sawyer"]
    );
    assert_eq!(values(&m, r#"//character[::onym = "tom"]::role"#), ["x"]);
    // Tom, Tom's: two word tokens by the pattern; the token inside
    // the speech is also his by pattern (the speech's prosopon is
    // Polly's, and the token's own annotation wins).
    assert_eq!(values(&m, r#"//token[::prosopon = "tom"] @| count"#), ["3"]);
    // Polly: the name span by its ref, the token by the pattern.
    assert_eq!(
        values(&m, r#"//character[::onym = "polly"]<-character @| count"#),
        ["3"]
    );
    assert_eq!(
        values(&m, r#"//dialogue-line->character::lemma"#),
        ["Aunt Polly"]
    );
    assert_eq!(
        values(&m, r#"//token[:: = "Mary"]->character::onym"#),
        ["mary"]
    );
}

/// by their litogramma sim, genoses are traits, the aphanes
/// monosims are properties, and a span stands outside the tree, flat,
/// joined to the text by its two ends.
#[test]
fn lit_keeps_the_inline_simmeres() {
    let tei = r##"<TEI xmlns="http://www.tei-c.org/ns/1.0">
<text><body>
<div type="chapter"><head>CHAPTER I</head>
<p><said who="#polly">“Tom!”</said></p>
<p>No answer. <said who="#polly">“What’s gone with that boy?”</said> she said.</p>
<p><said who="#tom">“Aunt <persName ref="#polly">Polly</persName>!”</said> he cried, in the <placeName ref="#garden">garden</placeName>.</p>
<p><foreign xml:lang="la">Sic transit</foreign> the <emph>glory</emph> of <date when="1876-06-01">June</date>.</p>
</div>
</body></text></TEI>"##;
    let m = quarb_text_koine::parse_lit_xml_as(tei, "tei").unwrap();
    // The whole-paragraph speech is a dialogue line, the inline
    // one a quotation wearing `<said>`; both know their speaker.
    assert_eq!(values(&m, "//dialogue-line::prosopon"), ["polly"]);
    // (a line of dialogue is the speaker's words)
    assert_eq!(values(&m, "//dialogue-line<SPOKEN> @| count"), ["1"]);
    assert_eq!(values(&m, "//dialogue-line::"), ["“Tom!”"]);
    // A span stands outside the tree (the user's ruling of
    // 2026-11-27: "it should ... sit outside of it, like milestones
    // do"; "<span>s have all the properties we are talking about, not
    // just quotation"): no step of the tree reaches one.
    assert_eq!(values(&m, "//*<span> @| count"), ["0"]);
    assert_eq!(
        values(&m, "*//quotation<said>::"),
        ["“What’s gone with that boy?”", "“Aunt Polly!”"]
    );
    assert_eq!(values(&m, "*//quotation<said>::prosopon"), ["polly", "tom"]);
    // With no token to lead to, each end leads to the span's block
    // and carries its place there, in characters; `:::start` and
    // `:::end` say the same of the span itself.
    assert_eq!(
        values(
            &m,
            r#"*//quotation<said>[::prosopon = "tom"] | %(to = (->start | :name); at = (->start | $-::at); till = (->end | $-::at); :::start; :::end)"#
        ),
        [r#"%(to = "paragraph"; at = 0; till = 13; start = 0; end = 13)"#]
    );
    assert_eq!(
        values(&m, "//paragraph[2]<-start | :name"),
        ["quotation", "annotation", "annotation"]
    );
    // The prose of the block is the words alone.
    assert_eq!(
        values(&m, "//paragraph[1]::"),
        ["No answer. “What’s gone with that boy?” she said."]
    );
    // A name inside a speech is a span of its own, told by its ends
    // and no child of the speech ("Spans are flat"); the name's
    // referent and the place's are their own fields.
    assert_eq!(values(&m, "*//annotation<persname>::"), ["Polly"]);
    assert_eq!(values(&m, "*//quotation/* @| count"), ["0"]);
    assert_eq!(
        values(
            &m,
            "*//annotation<persname> | %(out = :is-non-tree; up = :parent-name)"
        ),
        ["%(out = true; up = null)"]
    );
    assert_eq!(values(&m, "*//annotation<persname>::prosopon"), ["polly"]);
    assert_eq!(values(&m, "*//annotation<placename>::chora"), ["garden"]);
    assert_eq!(values(&m, "*//annotation<date>::chronos"), ["1876-06-01"]);
    // Foreign is emphasis with the language after the genos.
    assert_eq!(values(&m, "*//emphasis<foreign>:::lang"), ["la"]);
    assert_eq!(values(&m, "*//emphasis::"), ["Sic transit", "glory"]);
    // No key leaks into the prose.
    assert_eq!(values(&m, r#"//paragraph[:: *= "polly"] @| count"#), ["0"]);
}

/// The literary reading's tokens: a span reaches the tokens it
/// covers, a token answers the innermost span's fields.
#[test]
fn lit_spans_reach_their_tokens() {
    let tei = r##"<TEI xmlns="http://www.tei-c.org/ns/1.0">
<text><body>
<div type="chapter"><head>CHAPTER I</head>
<p><said who="#polly">“Tom!”</said></p>
<p>No answer. <said who="#polly">“What’s gone with that boy?”</said> she said.</p>
<p><said who="#tom">“Aunt <persName ref="#polly">Polly</persName>!”</said> he cried.</p>
</div>
</body></text></TEI>"##;
    let mut m = quarb_text_koine::parse_lit_xml_as(tei, "tei").unwrap();
    m.tokenize_with(None);
    assert_eq!(
        values(&m, r#"//dialogue-line[::prosopon = "polly"] @| count"#),
        ["1"]
    );
    assert_eq!(values(&m, "*//quotation<said> @| count"), ["2"]);
    assert_eq!(values(&m, "*//*<span> @| count"), ["3"]);
    // the tree holds each word once: a block's children are its
    // sentences
    assert_eq!(values(&m, "//quotation @| count"), ["0"]);
    assert_eq!(values(&m, "//paragraph/*<span> @| count"), ["0"]);
    // The two ends are positions, each told by the token that
    // follows it ("the end token is not included as the convention is
    // that the milestone points to the token following the position
    // it designates"): the first token a span covers, and the token
    // after its last. Back from a token, the spans that begin at it
    // and the spans that close just before it.
    assert_eq!(
        values(
            &m,
            r#"*//quotation<said>[::prosopon = "tom"] | %(s = (->start::); e = (->end::); :::start; :::end)"#
        ),
        [r#"%(s = "“"; e = "he"; start = 0; end = 13)"#]
    );
    assert_eq!(
        values(
            &m,
            "*//annotation<persname> | %(s = (->start::); e = (->end::); :::start; :::end)"
        ),
        [r#"%(s = "Polly"; e = "!"; start = 6; end = 11)"#]
    );
    assert_eq!(
        values(&m, r#"//token[:: = "Polly"]<-start | :name"#),
        ["annotation"]
    );
    assert_eq!(
        values(&m, r#"//token[:: = "!"]<-end | :name"#),
        ["annotation"]
    );
    assert_eq!(
        values(&m, r#"//token[:: = "he"]<-end | :name"#),
        ["quotation"]
    );
    assert_eq!(values(&m, r#"//token[:: = "Polly"]<-end @| count"#), ["0"]);
    // a span inside another is told by its ends: the names a speech
    // mentions
    assert_eq!(
        values(&m, "*//quotation<said>->token<-start<persname>::"),
        ["Polly"]
    );
    // The span reaches its tokens.
    assert_eq!(
        values(
            &m,
            r#"*//quotation<said>[::prosopon = "tom"]->token<word> @| count"#
        ),
        ["2"]
    );
    assert_eq!(
        values(
            &m,
            r#"*//quotation<said>[::prosopon = "polly"]->token<word> @| count"#
        ),
        ["5"]
    );
    // And a token is reached back by the spans that cover it: the
    // words of the two speeches, the name by its speech and by its
    // own span, and no token of a line that is a block (the first
    // paragraph is a dialogue line, no span).
    assert_eq!(
        values(&m, r#"//token<word>[<-token]:: @| join(" ")"#),
        ["What’s gone with that boy Aunt Polly"]
    );
    assert_eq!(
        values(&m, r#"//token[:: = "Polly"]<-token | :name"#),
        ["quotation", "annotation"]
    );
    assert_eq!(
        values(&m, r#"//token[:: = "Aunt"]<-token::prosopon"#),
        ["tom"]
    );
    assert_eq!(values(&m, r#"//token[:: = "Tom"]<-token @| count"#), ["0"]);
    // A token answers the innermost span covering it, else its
    // block: the name's referent on "Polly", the speaker on the
    // rest of Tom's cry, the dialogue line's speaker on "Tom!".
    assert_eq!(
        values(&m, r#"//token<word>[::prosopon = "polly"]:: @| join(" ")"#),
        ["Tom What’s gone with that boy Polly"]
    );
    assert_eq!(
        values(&m, r#"//token<word>[::prosopon = "tom"]::"#),
        ["Aunt"]
    );
    // The shape beneath a speech block is the corpus reading's.
    assert_eq!(values(&m, "//dialogue-line/sentence/token @| count"), ["4"]);
}

/// Ruling #37 through the koine route: core stichoi become
/// verse/stanza/line with the line taxis.
#[test]
fn stichoi_lower_to_the_verse_vocabulary() {
    let m = parse_str(
        "@@@!koine\n\n@@@=\nHappy the man, whose wish && care\nA few paternal acres bound\n=@@@\n",
        Path::new("."),
    )
    .unwrap();
    assert_eq!(values(&m, "//poetry @| count"), ["1"]);
    assert_eq!(
        values(&m, "//line[::taxis = 2]::"),
        ["A few paternal acres bound"]
    );
}

#[test]
fn bibtex_mounts_as_bib_entries() {
    // atrep's importer parses BibTeX/BibLaTeX into bibliogramma;
    // the entries land as bib blocks with the campi and genera
    // canonicalized to the Latin vocabulary — BibLaTeX's
    // journaltitle answers as ::ephemeris, @book as <liber>.
    let m = quarb_text_koine::parse_bibtex(
        "@book{knuth84,\n  author = {Donald E. Knuth},\n  title = {The {TeX}book},\n  year = 1984,\n}\n\
         @article{lamport94,\n  author = \"Leslie Lamport\",\n  title = {How to Write a Long Formula},\n  journaltitle = {Formal Aspects},\n  year = {1994},\n}\n",
    )
    .unwrap();
    assert_eq!(values(&m, "//bib::onym"), ["knuth84", "lamport94"]);
    assert_eq!(
        values(&m, "//bib::auctor"),
        ["Donald E. Knuth", "Leslie Lamport"]
    );
    assert_eq!(values(&m, "//bib<liber>::onym"), ["knuth84"]);
    assert_eq!(values(&m, "//bib[::ephemeris]::onym"), ["lamport94"]);
    assert_eq!(values(&m, "//bib:::genus"), ["liber", "commentarius"]);
    // The plain form: the full data, values in source order.
    assert_eq!(
        values(&m, r#"//bib[::onym = "knuth84"]::"#),
        ["Donald E. Knuth. The {TeX}book. 1984"]
    );
    // The alias census removes the friction: BibLaTeX's own
    // field names — and any covered language, case-insensitively
    // — answer beside the Latin canon. On a bib node the fields
    // outrank the general vocabulary, so ::title is titulus.
    assert_eq!(
        values(&m, "//bib::author"),
        ["Donald E. Knuth", "Leslie Lamport"]
    );
    assert_eq!(
        values(&m, "//bib::title"),
        ["The {TeX}book", "How to Write a Long Formula"]
    );
    assert_eq!(values(&m, "//bib[::journaltitle]::onym"), ["lamport94"]);
    assert_eq!(values(&m, "//bib[::journal]::onym"), ["lamport94"]);
    assert_eq!(values(&m, "//bib::год"), ["1984", "1994"]);
    assert_eq!(
        values(&m, "//bib::Titel"),
        ["The {TeX}book", "How to Write a Long Formula"]
    );
}

#[test]
fn endo_links_become_refs() {
    // The org route: [[target][desc]] arrives as the `><` link
    // endo whose grammata is the target — the mention lands as a
    // ref, external by URL, internal by fragment.
    let m = quarb_text_koine::parse_org(
        "* Guide\n\nSee [[https://quarb.org/spec][the spec]] and [[#usage]].\n",
    )
    .unwrap();
    assert_eq!(
        values(&m, "//ref | %(t = ::target; i = :::resolved)"),
        [
            "%(t = \"https://quarb.org/spec\"; i = null)",
            "%(t = \"#usage\"; i = false)"
        ]
    );
    // The importers' own normalization keeps the target visible.
    assert_eq!(
        values(&m, "//paragraph::"),
        ["See the spec (https://quarb.org/spec) and #usage."]
    );
}

#[test]
fn markdown_route_links_and_footnotes() {
    // atrep 0.3.1: the visible-URL link sim and the markdown
    // footnote extension both reach the koine route — links as
    // ref nodes (the autolink IS the sim; [text](url) projects
    // as "text (url)"), footnotes as the shared apparatus.
    let m = quarb_text_koine::parse_markdown(
        "See [the spec](https://quarb.org/spec) and <https://quarb.org>.\n\n\
         A note[^1].\n\n[^1]: The footnote body.\n",
    )
    .unwrap();
    assert_eq!(
        values(&m, "//ref::target"),
        ["https://quarb.org/spec", "https://quarb.org"]
    );
    assert_eq!(
        values(&m, "//paragraph[1]::"),
        ["See the spec (https://quarb.org/spec) and https://quarb.org."]
    );
    assert_eq!(
        values(&m, "//*<deixis>->footnote::"),
        ["The footnote body."]
    );
}

/// A cast table's pattern of several words matches a run of word
/// tokens under one parent (the first token is the mention), a
/// `prefix` column is a stem, and a drama speech resolves by its
/// printed prefix.
#[test]
fn lit_cast_table_runs_and_speeches() {
    let tei = r##"<TEI xmlns="http://www.tei-c.org/ns/1.0">
<text><body>
<div type="act"><head>ACT I</head>
<sp><speaker>Aunt Polly</speaker><p>Tom! Where is that boy?</p></sp>
<p>Aunt Polly looked; Aunt
Polly sighed. Polly's cat slept.</p>
</div>
</body></text></TEI>"##;
    let mut m = quarb_text_koine::parse_lit_xml_as(tei, "tei").unwrap();
    m.tokenize_with(None);
    let dir = std::env::temp_dir().join(format!("quarb-cast-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let csv = dir.join("cast.csv");
    std::fs::write(&csv, "id,prefix,name,role\npolly,Aunt Polly,Aunt Polly,the guardian\ntom,Tom,Tom Sawyer,the boy\n").unwrap();
    let rows = quarb_text::CastRow::read_csv(csv.to_str().unwrap()).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(rows[0].words, 2);
    m.apply_cast(&rows);
    // "Aunt Polly" twice as a run under one paragraph, the first
    // token the mention; the bare "Polly's" is not the two-word
    // pattern; the words of her speech answer her through their
    // block, as before; "Tom!" once.
    assert_eq!(
        values(&m, r#"//token[::prosopon = "polly"][:: = "Aunt"] @| count"#),
        ["2"]
    );
    assert_eq!(
        values(
            &m,
            r#"//token[::prosopon = "polly"][:: = "Polly"] @| count"#
        ),
        ["0"]
    );
    assert_eq!(
        values(&m, r#"//token[::prosopon = "polly"][:: = "boy"] @| count"#),
        ["1"]
    );
    assert_eq!(values(&m, r#"//token[::prosopon = "tom"] @| count"#), ["1"]);
    assert_eq!(values(&m, r#"//SPEECH->character::onym"#), ["polly"]);
    assert_eq!(
        values(
            &m,
            r#"//character[::onym = "polly"]<-character[:name = "token"] @| count"#
        ),
        ["2"]
    );
    assert_eq!(
        values(&m, r#"//character[::onym = "polly"]::role"#),
        ["the guardian"]
    );
}

const RNC: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<html>
<head>
<meta content="А. С. Пушкин" name="author"/>
<title>Капитанская дочка</title>
</head>
<body>
<p><se><w><ana lex="отец" gr="S,m,anim=sg,nom" sem="r:concr t:hum"/>Отец</w> <w><ana lex="мой" gr="A-PRO=m,sg,nom"/>мой</w> <w><ana lex="служить" gr="V,ipf,intr,act=praet,sg,indic,m"/>служил</w>.</se> <se><w><ana lex="я" gr="S-PRO,sg,1p=nom"/>Я</w> <w><ana lex="жить" gr="V,ipf,intr,act=praet,sg,indic,m"/>жил</w> <w><ana lex="недоросль" gr="S,m,anim=sg,ins"/><ana lex="недоросль" gr="S,m,anim=pl,dat"/>недорослем</w>.</se></p>
<p><se><w><ana lex="матушка" gr="S,f,anim=sg,nom"/>Матушка</w> <w><ana lex="быть" gr="V,ipf,intr,act=praet,sg,indic,f"/>была</w> <w><ana lex="ещё" gr="ADV"/>ещё</w> <w><ana lex="я" gr="S-PRO,sg,1p=ins"/>мною</w> <w><ana lex="брюхатый" gr="A=f,sg,nom,plen"/>брюхата</w>.</se></p>
</body>
</html>
"#;

/// The parsing pack: a corpus the source itself parsed
/// mounts with its own tokens and sentences — the RNC export's
/// `w`/`ana` become tokens carrying lemma, part of speech,
/// features and semantic class; the untokenized punctuation is
/// still a token; the prose is untouched.
#[test]
fn parsing_pack_rnc() {
    assert_eq!(quarb_text_koine::detect_xml_kind(RNC), Some("rnc"));
    let mut m = quarb_text_koine::parse_lit_xml_as(RNC, "rnc").unwrap();
    m.tokenize_with(None);
    assert_eq!(
        values(&m, r#"//paragraph[:: *= "недорослем"]::"#),
        ["Отец мой служил. Я жил недорослем."]
    );
    // Every prose block has its sentence; the declared ones carry
    // the source's id (a running number here).
    assert_eq!(values(&m, "//sentence[::id]::id"), ["1", "2", "3"]);
    assert_eq!(
        values(&m, r#"//sentence[::id = "1"]::"#),
        ["Отец мой служил."]
    );
    assert_eq!(values(&m, r#"//token[::lemma = "служить"]::"#), ["служил"]);
    assert_eq!(values(&m, r#"//token[::upos = "S"] @| count"#), ["3"]);
    assert_eq!(
        values(&m, r#"//token[:: = "Отец"]::feats"#),
        ["m,anim=sg,nom"]
    );
    assert_eq!(
        values(&m, r#"//token[:: = "Отец"]::sem"#),
        ["r:concr_t:hum"]
    );
    assert_eq!(
        values(&m, r#"//token[:: = "недорослем"]::alt"#),
        ["недоросль S m,anim=pl,dat"]
    );
    assert_eq!(values(&m, "//sentence[::id]//token<punct> @| count"), ["3"]);
    assert_eq!(values(&m, "//sentence[::id]//token<word> @| count"), ["11"]);
    // The corpus reading of the same file carries the layer too.
    let mut c = quarb_text_koine::parse_xml_as(RNC, "rnc").unwrap();
    c.tokenize_with(None);
    assert_eq!(values(&c, r#"//token[::lemma = "я"] @| count"#), ["2"]);
}

/// TEI's `w`/`pc`/`s` (at-epimerismos through atrep's importer):
/// the sentence ids, the lemma and part of speech, every
/// `Key=Value` of `msd` as a property; a `w` without attributes
/// stays plain prose.
#[test]
fn parsing_pack_tei() {
    let tei = r##"<TEI xmlns="http://www.tei-c.org/ns/1.0">
<text><body>
<p><s xml:id="s1"><w lemma="школа" pos="NOUN" msd="Case=Nom|Number=Sing">Школа</w> <w lemma="учить" pos="VERB">учит</w><pc pos="PUNCT">.</pc></s> <s>Plain <w>words</w> stay.</s></p>
</body></text></TEI>"##;
    let mut m = quarb_text_koine::parse_lit_xml_as(tei, "tei").unwrap();
    m.tokenize_with(None);
    assert_eq!(
        values(&m, "/paragraph[1]::"),
        ["Школа учит. Plain words stay."]
    );
    assert_eq!(values(&m, "//sentence @| count"), ["2"]);
    assert_eq!(values(&m, "//sentence[1]::id"), ["s1"]);
    assert_eq!(values(&m, r#"//token[:: = "Школа"]::Case"#), ["Nom"]);
    assert_eq!(values(&m, r#"//token[::upos = "VERB"]::lemma"#), ["учить"]);
    assert_eq!(
        values(&m, r#"//sentence[1]//token[:: = "."]::upos"#),
        ["PUNCT"]
    );
    assert_eq!(values(&m, r#"//token[:: = "words"]::lemma"#), [""]);
    assert_eq!(values(&m, "//sentence[2]//token<word> @| count"), ["3"]);
}

/// PROIEL: heads point at token onyms — `->head` and `<-head`
/// follow them, the relation is `::deprel`.
#[test]
fn parsing_pack_proiel() {
    let proiel = r#"<?xml version="1.0" encoding="UTF-8"?>
<proiel schema-version="2.0">
<source id="atrep" language="und">
<title>Greek New Testament</title>
<div>
<title>Matthew</title>
<sentence id="1">
<token id="1" form="Βίβλος" citation-part="MATT 1.1" lemma="βίβλος" part-of-speech="Nb" morphology="-s---fn--i" head-id="2" relation="sub" presentation-after=" "/>
<token id="2" form="γενέσεως" citation-part="MATT 1.1" lemma="γένεσις" part-of-speech="Nb" morphology="-s---fg--i" relation="pred" presentation-after=" "/>
<token id="3" form="Ἰησοῦ" citation-part="MATT 1.1" lemma="Ἰησοῦς" part-of-speech="Ne" morphology="-s---mg--i" head-id="2" relation="atr" presentation-after="."/>
</sentence>
</div>
</source>
</proiel>
"#;
    assert_eq!(quarb_text_koine::detect_xml_kind(proiel), Some("proiel"));
    let mut m = quarb_text_koine::parse_lit_xml_as(proiel, "proiel").unwrap();
    m.tokenize_with(None);
    assert_eq!(
        values(&m, r#"//token[:: = "Βίβλος"]->head::"#),
        ["γενέσεως"]
    );
    assert_eq!(values(&m, r#"//token[:: = "Βίβλος"]::deprel"#), ["sub"]);
    assert_eq!(
        values(&m, r#"//token[:: = "γενέσεως"]<-head @| count"#),
        ["2"]
    );
    assert_eq!(
        values(&m, r#"//token[:: = "Ἰησοῦ"]::feats"#),
        ["-s---mg--i"]
    );
}

/// Citation coordinates: `?scheme=` turns USFM's chapter and verse
/// markers into milestones with full-path values under the scheme,
/// and `::milestone` answers the one in force at any node: a token's,
/// a sentence's, a paragraph's; a container reads its first milestone.
///
/// A milestone stands outside the tree and points to the text (the
/// user's rulings of 2026-11-27: "milestones are not wrappers, they
/// are single positions ... So milestones as nodes in a tree - no!";
/// "use scheme's own name, or just "milestone" if not provided";
/// "next block's first token"): no step of the tree reaches one, its
/// scheme holds it outside the tree (`*//web/jhn.3.16`, the rulings
/// of the same day), and each leads by the edge `milestone` to the
/// token at whose start it stands. `::cite` is the
/// hierarchy alone ("I don't think ::cite should include the
/// milestone, only the hierarchy"), and `::milestones` the record of
/// every scheme ("a record ::milestones for several").
#[test]
fn lit_scheme_and_milestones() {
    let usfm = "\\id JHN\n\\h John\n\\c 3\n\\p\n\\v 16 For God so loved the world. \\v 17 For God sent the Son.\n\\c 4\n\\p\n\\v 1 The Lord knew.\n";
    // with no token the edge leads to the block the milestone stands
    // in, and from one that closes its block (a chapter's, met
    // between two paragraphs) to the next
    let m = quarb_text_koine::parse_lit_xml_as_with(usfm, "usfm", Some("web")).unwrap();
    assert_eq!(
        values(&m, "*//web/* | %(::value; to = (->milestone | :name))"),
        [
            r#"%(value = "jhn.3"; to = "paragraph")"#,
            r#"%(value = "jhn.3.16"; to = "paragraph")"#,
            r#"%(value = "jhn.3.17"; to = "paragraph")"#,
            r#"%(value = "jhn.4"; to = "paragraph")"#,
            r#"%(value = "jhn.4.1"; to = "paragraph")"#,
        ]
    );
    assert_eq!(
        values(&m, r#"//paragraph | (<-milestone::value @| join(" "))"#),
        ["", "", "jhn.3 jhn.3.16 jhn.3.17", "jhn.4 jhn.4.1"]
    );
    let mut m = quarb_text_koine::parse_lit_xml_as_with(usfm, "usfm", Some("web")).unwrap();
    m.tokenize_with(None);
    assert_eq!(values(&m, "//milestone @| count"), ["0"]);
    assert_eq!(
        values(&m, "*//web/*::value"),
        ["jhn.3", "jhn.3.16", "jhn.3.17", "jhn.4", "jhn.4.1"]
    );
    // the scheme is the node that holds them, and a milestone is
    // named by its value
    assert_eq!(
        values(
            &m,
            "*//*<scheme> | %(:name; :kind; out = :is-non-tree; n = (/* @| count))"
        ),
        [r#"%(name = "web"; kind = "scheme"; out = true; n = 5)"#]
    );
    assert_eq!(values(&m, "*//web/jhn.3.16->milestone::"), ["For"]);
    assert_eq!(values(&m, "*//*<milestone> @| count"), ["5"]);
    assert_eq!(values(&m, "*//milestone @| count"), ["0"]);
    assert_eq!(
        values(
            &m,
            "*//web/*[1] | %(::scheme; :name; :kind; out = :is-non-tree; up = :parent-name)"
        ),
        [r#"%(scheme = "web"; name = "jhn.3"; kind = "milestone"; out = true; up = "web")"#]
    );
    // the token at whose start each stands, by its number in the text
    assert_eq!(
        values(
            &m,
            "*//web/* | %(::value; to = (->milestone::); n = (->milestone:::n))"
        ),
        [
            r#"%(value = "jhn.3"; to = "For"; n = 3)"#,
            r#"%(value = "jhn.3.16"; to = "For"; n = 3)"#,
            r#"%(value = "jhn.3.17"; to = "For"; n = 10)"#,
            r#"%(value = "jhn.4"; to = "The"; n = 16)"#,
            r#"%(value = "jhn.4.1"; to = "The"; n = 16)"#,
        ]
    );
    assert_eq!(
        values(
            &m,
            r#"//token[:: = "For"] | %(n = :::n; here = (<-milestone::value @| join(" ")))"#
        ),
        [
            r#"%(n = 3; here = "jhn.3 jhn.3.16")"#,
            r#"%(n = 10; here = "jhn.3.17")"#,
        ]
    );
    // the milestone in force, one identifier; the record of the
    // schemes; the hierarchy, which a scripture with no section has
    // none of
    assert_eq!(
        values(
            &m,
            r#"//token[:: = "loved"] | %(::milestone; ::milestones; ::cite)"#
        ),
        [r#"%(milestone = "jhn.3.16"; milestones = %(web = "jhn.3.16"); cite = @())"#]
    );
    assert_eq!(
        values(&m, r#"//token[:: = "sent"]::milestone"#),
        ["jhn.3.17"]
    );
    assert_eq!(
        values(&m, r#"//token[:: = "knew"]::milestone"#),
        ["jhn.4.1"]
    );
    assert_eq!(
        values(&m, r#"//sentence[::milestone = "jhn.3.17"]::"#),
        ["For God sent the Son."]
    );
    assert_eq!(
        values(&m, "//paragraph | %(::milestone; ::cite)"),
        [
            "%(milestone = null; cite = @())",
            "%(milestone = null; cite = @())",
            r#"%(milestone = "jhn.3.16"; cite = @())"#,
            r#"%(milestone = "jhn.4.1"; cite = @())"#,
        ]
    );
    assert_eq!(values(&m, "^::milestone"), ["jhn.3"]);
    // a milestone reads itself, and has no place among the sections
    assert_eq!(
        values(&m, "*//web/*[2] | %(::value; ::milestone; ::cite)"),
        [r#"%(value = "jhn.3.16"; milestone = "jhn.3.16"; cite = null)"#]
    );
    // A scripture's markers need no option (the user's rulings of
    // 2026-11-27: "Agreed with all three recommendations", and of the
    // scheme's name, "it must have some kind of scheme name"): where
    // the mount names no scheme they are milestones under `usfm`, for
    // the book codes. (They were none without `?scheme=`.)
    let mut p = quarb_text_koine::parse_lit_xml_as(usfm, "usfm").unwrap();
    p.tokenize_with(None);
    assert_eq!(
        values(&p, "*//usfm/*::value"),
        ["jhn.3", "jhn.3.16", "jhn.3.17", "jhn.4", "jhn.4.1"]
    );
    // A scripture's marks wear their units, as a Stephanus page and
    // section do (the user's ruling of 2026-11-28, and atrep 0.5.0,
    // whose importer gives a chapter's milestone the unit `chapter`
    // and a verse's `verse`): the trait after the scheme's.
    assert_eq!(
        values(&p, "*//usfm/* | %(::value; t = :traits)"),
        [
            r#"%(value = "jhn.3"; t = @("milestone"; "usfm"; "chapter"))"#,
            r#"%(value = "jhn.3.16"; t = @("milestone"; "usfm"; "verse"))"#,
            r#"%(value = "jhn.3.17"; t = @("milestone"; "usfm"; "verse"))"#,
            r#"%(value = "jhn.4"; t = @("milestone"; "usfm"; "chapter"))"#,
            r#"%(value = "jhn.4.1"; t = @("milestone"; "usfm"; "verse"))"#,
        ]
    );
    assert_eq!(values(&p, r"^\usfm/*<chapter>::value"), ["jhn.3", "jhn.4"]);
    assert_eq!(values(&p, r"^\usfm/*<verse> @| count"), ["3"]);
    // so a chapter's stretch runs to the next chapter, and a verse's
    // to the next verse. (With no unit every mark was of one kind,
    // and a chapter's stretch ended at its own first verse: empty.)
    assert_eq!(
        values(&p, r"^\usfm/jhn.3 | text:milestone-span"),
        ["For God so loved the world. For God sent the Son."]
    );
    assert_eq!(
        values(&p, r"^\usfm/jhn.3.16 | text:milestone-span"),
        ["For God so loved the world."]
    );
    assert_eq!(
        values(&p, r"^\usfm/jhn.3.17 | text:milestone-span"),
        ["For God sent the Son."]
    );
    assert_eq!(
        values(
            &p,
            r#"//token[:: = "loved"] | %(::milestone; ::milestones; ::cite)"#
        ),
        [r#"%(milestone = "jhn.3.16"; milestones = %(usfm = "jhn.3.16"); cite = @())"#]
    );
    assert_eq!(
        values(
            &p,
            r#"//token[<-milestone] | (<-milestone::value @| join(" "))"#
        ),
        ["jhn.3 jhn.3.16", "jhn.3.17", "jhn.4 jhn.4.1"]
    );
    // the text level too
    let t = quarb_text_koine::parse_xml_as(usfm, "usfm").unwrap();
    assert_eq!(values(&t, "*//usfm/* @| count"), ["5"]);
    assert_eq!(
        values(&t, "//paragraph::milestone"),
        ["", "", "jhn.3.16", "jhn.4.1"]
    );
    // a document that is no scripture gains none
    let md = quarb_text_koine::parse_markdown("# The Play\n\nA word here.\n").unwrap();
    assert_eq!(values(&md, "*//*<milestone> @| count"), ["0"]);
    assert_eq!(values(&md, "*//*<scheme> @| count"), ["0"]);
}

/// `?scheme=` and `?milestones=inline` under every reading (the
/// user's words of 2026-11-27: "Let's add a ?milestones=inline mount
/// option that simply inserts them into the plain text as
/// "[jhn.3.16]" - that way users can use simple pattern matching to
/// find them"). The text and koine levels keep the milestones a
/// source declares (they dropped them, and took no scheme); the marks
/// are written where the mount asks, each where its milestone stands,
/// the mark of one that closes its block at the start of the next
/// paragraph or line.
#[test]
fn milestones_are_written_into_the_prose_by_the_option() {
    use quarb_text_koine::{Citing, with_citing};
    // (a `\s1` heading is a paragraph of this reading: it takes the
    // chapter's mark as any paragraph does)
    let usfm = "\\id JHN\n\\h John\n\\c 3\n\\p\n\\v 16 For God so loved the world. \\v 17 For God sent the Son.\n\\c 4\n\\s1 The Woman of Samaria\n\\p\n\\v 1 The Lord knew.\n";
    let web = |inline: bool| Citing {
        scheme: Some("web".into()),
        inline,
    };
    const VERSES: [&str; 5] = ["jhn.3", "jhn.3.16", "jhn.3.17", "jhn.4", "jhn.4.1"];
    // the text level under a scheme: the milestones, the prose as it was
    let m = with_citing(web(false), || {
        quarb_text_koine::parse_xml_as(usfm, "usfm").unwrap()
    });
    assert_eq!(values(&m, "*//web/*::value"), VERSES);
    assert_eq!(
        values(&m, "//paragraph::"),
        [
            "jhn",
            "John",
            "For God so loved the world. For God sent the Son.",
            "The Woman of Samaria",
            "The Lord knew.",
        ]
    );
    assert_eq!(
        values(&m, "//paragraph::milestone"),
        ["", "", "jhn.3.16", "jhn.4", "jhn.4.1"]
    );
    // the marks written
    let m = with_citing(web(true), || {
        quarb_text_koine::parse_xml_as(usfm, "usfm").unwrap()
    });
    assert_eq!(values(&m, "*//web/*::value"), VERSES);
    assert_eq!(
        values(&m, "//paragraph::"),
        [
            "jhn",
            "John",
            "[jhn.3] [jhn.3.16] For God so loved the world. [jhn.3.17] For God sent the Son.",
            "[jhn.4] The Woman of Samaria",
            "[jhn.4.1] The Lord knew.",
        ]
    );
    // the option alone: a scripture's markers need no scheme named
    // (they were milestones only under one, and the option alone
    // wrote nothing)
    let m = with_citing(
        Citing {
            scheme: None,
            inline: true,
        },
        || quarb_text_koine::parse_xml_as(usfm, "usfm").unwrap(),
    );
    assert_eq!(values(&m, "*//usfm/*::value"), VERSES);
    assert_eq!(
        values(&m, "//paragraph[3]::"),
        ["[jhn.3] [jhn.3.16] For God so loved the world. [jhn.3.17] For God sent the Son."]
    );
    // with tokens the mark is prose, and its milestone stands at it
    let mut m = with_citing(web(true), || {
        quarb_text_koine::parse_lit_xml_as(usfm, "usfm").unwrap()
    });
    m.tokenize_with(None);
    assert_eq!(
        values(&m, r#"//token | :: @| join(" ")"#),
        [
            "jhn John [ jhn . 3 ] [ jhn . 3.16 ] For God so loved the world . [ jhn . 3.17 ] For \
          God sent the Son . [ jhn . 4 ] The Woman of Samaria [ jhn . 4.1 ] The Lord knew ."
        ]
    );
    assert_eq!(
        values(
            &m,
            "*//web/* | %(::value; to = (->milestone::); n = (->milestone:::n))"
        ),
        [
            r#"%(value = "jhn.3"; to = "["; n = 3)"#,
            r#"%(value = "jhn.3.16"; to = "["; n = 8)"#,
            r#"%(value = "jhn.3.17"; to = "["; n = 20)"#,
            r#"%(value = "jhn.4"; to = "["; n = 31)"#,
            r#"%(value = "jhn.4.1"; to = "["; n = 40)"#,
        ]
    );
    assert_eq!(
        values(&m, r#"//token[:: = "loved"] | %(::milestone; at = :::at)"#),
        [r#"%(milestone = "jhn.3.16"; at = 30)"#]
    );
    // the scheme a caller names itself still stands alone, and what
    // one read was asked does not reach the next
    let m = quarb_text_koine::parse_lit_xml_as_with(usfm, "usfm", Some("web")).unwrap();
    assert_eq!(values(&m, "*//web/* @| count"), ["5"]);
    assert_eq!(values(&m, "//paragraph[5]::"), ["The Lord knew."]);
    let m = quarb_text_koine::parse_xml_as(usfm, "usfm").unwrap();
    assert_eq!(values(&m, "*//web @| count"), ["0"]);
    assert_eq!(values(&m, "*//usfm/* @| count"), ["5"]);
    assert_eq!(
        values(&m, "//paragraph[3]::"),
        ["For God so loved the world. For God sent the Son."]
    );
    // a line of verse takes its mark, and a callout after a mark
    // keeps its place in the prose as written
    let mark = "\\id MRK\n\\c 1\n\\p\n\\v 1 The beginning\\f + \\fr 1:1 \\ft A note.\\f* of the Good News.\n\\p\n\\v 2 As it is written,\n\\q1 Behold, I send my messenger,\n\\q2 who will prepare your way:\n\\q1\n\\v 3 the voice of one crying,\n\\q2 Make ready the way!\n\\p\n\\v 4 John came.\n";
    let mut m = with_citing(web(true), || {
        quarb_text_koine::parse_lit_xml_as(mark, "usfm").unwrap()
    });
    m.tokenize_with(None);
    assert_eq!(
        values(&m, "//paragraph::"),
        [
            "mrk",
            "[mrk.1] [mrk.1.1] The beginning of the Good News.",
            "[mrk.1.2] As it is written,",
            "[mrk.1.4] John came.",
        ]
    );
    assert_eq!(
        values(&m, "//line::"),
        [
            "Behold, I send my messenger,",
            "who will prepare your way:",
            "[mrk.1.3] the voice of one crying,",
            "Make ready the way!",
        ]
    );
    assert_eq!(
        values(
            &m,
            "//token<noteref> | .w(::) | ->footnote | %($.w; at = $-::at)"
        ),
        [r#"%(w = "beginning"; at = 31)"#]
    );
}

/// A callout on a speech's speaker line is the speech's, at its
/// place in the line (the user's ruling of 2026-11-27: "Agreed with
/// the edge leaving the speech and counting into the speaker line").
/// The line is the speech's lemma and holds no token, so under a
/// reading with tokens the edge leaves the speech too. It fell to the
/// speech's first paragraph, with no place: that paragraph counted
/// two notes where it cites one.
#[test]
fn a_callout_on_the_speaker_line_is_the_speechs() {
    const EDGES: &str =
        "//*<noteref> | .from(:name) | ->footnote | %($.from; at = $-::at; note = ::)";
    const SPEECHES: &str = "//SPEECH | %(::lemma; notes = (->footnote @| count))";
    const SAID: &str = "//SPEECH/paragraph | (->footnote @| count)";
    // the speaker's name as the place reads it
    const BEFORE: &str =
        "//SPEECH<noteref> | .l(::lemma) | ->footnote | .at($-::at) | $.l | substr(..($.at))";
    let tei = r#"<TEI xmlns="http://www.tei-c.org/ns/1.0"><text><body><div><head>ACT III</head>
<sp><speaker>HAMLET<note place="foot">The Folio prints Ham. here.</note></speaker>
<p>To be, or not to be, that is the question.<note place="foot">The Second Quarto reads thus.</note></p></sp>
<sp><speaker>OPHELIA</speaker>
<p>Good my lord, how does your honour for this many a day?</p></sp>
</div></body></text></TEI>"#;
    let atd = "@@@!litogramma\n\n@#() Hamlet\n\n@: HAMLET@^(n1)\nTo be, or not to be, that is the question.@^(n2)\n:@\n\n@: OPHELIA\nGood my lord, how does your honour for this many a day?\n:@\n\n@^\nThe Folio prints Ham. here.\n^@(n1)\n\n@^\nThe Second Quarto reads thus.\n^@(n2)\n\n#@\n";
    let text = [
        quarb_text_koine::parse_xml_as(tei, "tei").unwrap(),
        quarb_text_koine::parse_str(atd, Path::new("")).unwrap(),
    ];
    for m in &text {
        assert_eq!(
            values(m, EDGES),
            [
                r#"%(from = "speech"; at = 6; note = "The Folio prints Ham. here.")"#,
                r#"%(from = "paragraph"; at = 42; note = "The Second Quarto reads thus.")"#,
            ]
        );
        assert_eq!(
            values(m, SPEECHES),
            [
                r#"%(lemma = "HAMLET"; notes = 1)"#,
                r#"%(lemma = "OPHELIA"; notes = 0)"#,
            ]
        );
        assert_eq!(values(m, SAID), ["1", "0"]);
        assert_eq!(values(m, BEFORE), ["HAMLET"]);
    }
    // with tokens: the line holds none, and the edge leaves the speech
    let mut m = quarb_text_koine::parse_lit_xml_as(tei, "tei").unwrap();
    m.tokenize_with(None);
    assert_eq!(
        values(&m, EDGES),
        [
            r#"%(from = "speech"; at = 6; note = "The Folio prints Ham. here.")"#,
            r#"%(from = "token"; at = 42; note = "The Second Quarto reads thus.")"#,
        ]
    );
    assert_eq!(values(&m, SAID), ["0", "0"]);
    // a verse speech: the same, and a line's callout is its line's
    let verse = "@@@!litogramma\n\n@#() Hamlet\n\n@:~ HAMLET@^(n1)\nTo be, or not to be,@^(n2)\nthat is the question.\n~:@\n\n@^\nThe Folio prints Ham. here.\n^@(n1)\n\n@^\nThe Second Quarto reads thus.\n^@(n2)\n\n#@\n";
    let m = quarb_text_koine::parse_str(verse, Path::new("")).unwrap();
    assert_eq!(
        values(&m, EDGES),
        [
            r#"%(from = "speech"; at = 6; note = "The Folio prints Ham. here.")"#,
            r#"%(from = "line"; at = 20; note = "The Second Quarto reads thus.")"#,
        ]
    );
    assert_eq!(values(&m, SPEECHES), [r#"%(lemma = "HAMLET"; notes = 1)"#]);
}

/// An editor or a translator a TEI header names is declared
/// (`::head:editor`) and no part of the text, as the title and the
/// author are (the Readings: a title the document only declares "is
/// no part of the text on this level either: it leaves no sentence
/// and no token"). atrep's importer hoists the header's `<editor>`
/// to the top as a line beside the title's and the author's; that
/// line was not taken out with them, and stood as the text's first
/// paragraph, tokens and all. (Lang's finding on the Perseus
/// Apology: "Harold North Fowler" before the first section.)
#[test]
fn a_declared_editor_is_no_part_of_the_text() {
    let tei = r#"<TEI xmlns="http://www.tei-c.org/ns/1.0"><teiHeader><fileDesc><titleStmt><title>Apology</title><author>Plato</author><editor role="translator">Harold North Fowler</editor></titleStmt><publicationStmt><p>test</p></publicationStmt><sourceDesc><p>test</p></sourceDesc></fileDesc></teiHeader>
<text><body><div><head>Apology</head>
<p>How you, men of Athens, have been affected.</p></div></body></text></TEI>"#;
    for lit in [false, true] {
        let mut m = if lit {
            quarb_text_koine::parse_lit_xml_as(tei, "tei").unwrap()
        } else {
            quarb_text_koine::parse_xml_as(tei, "tei").unwrap()
        };
        assert_eq!(
            values(&m, "^ | %(::title; ::author; e = ::head:editor)"),
            [r#"%(title = "Apology"; author = "Plato"; e = "Harold North Fowler")"#],
            "{lit}"
        );
        assert_eq!(values(&m, "/* | :name"), ["section"], "{lit}");
        assert_eq!(values(&m, "//paragraph @| count"), ["1"], "{lit}");
        m.tokenize_with(None);
        assert_eq!(
            values(&m, r#"//token[:: = "Fowler"] @| count"#),
            ["0"],
            "{lit}"
        );
        assert_eq!(values(&m, "//token[1]::"), ["Apology"], "{lit}");
    }
}

/// Old spelling: under a spelling table the tokens'
/// `::lower` and `::modern` read the modern spelling of a
/// historical edition, `::` stays the edition's own, and an
/// unknown table refuses.
#[test]
fn corpus_modernize_folds_old_spelling() {
    let md = "Я ѣхалъ на перекладныхъ изъ Тифлиса. Міръ объѣхалъ.\n";
    let mut m = quarb_text_koine::parse_markdown(md).unwrap();
    assert!(m.set_orthography("klingon").is_err());
    m.set_orthography("дореформенная").unwrap();
    m.tokenize_with(None);
    assert_eq!(values(&m, r#"//token[::lower = "ехал"]::"#), ["ѣхалъ"]);
    assert_eq!(values(&m, r#"//token[:: = "Міръ"]::modern"#), ["Мир"]);
    assert_eq!(
        values(&m, r#"//token[:: = "объѣхалъ"]::lower"#),
        ["объехал"]
    );
    assert_eq!(values(&m, r#"//token[::lower = "изъ"] @| count"#), ["0"]);
    assert_eq!(values(&m, r#"//token[::lower = "из"] @| count"#), ["1"]);
}

/// `::cite` is the hierarchy: the titles of the sections that enclose
/// the node, from the outermost in, a list (the user's words of
/// 2026-11-27: "what I was talking about was a list of hierarchical
/// nodes"). A section's own title closes its own, and the document,
/// which no section encloses, answers the empty list. (The titles
/// were one text, joined by " / ", through pin 43.)
#[test]
fn cite_lists_the_sections_around_a_node() {
    let md =
        "# The Play\n\n## Act One\n\n### Scene II\n\nA word here.\n\n## Act Two\n\nAnother word.\n";
    let mut m = quarb_text_koine::parse_markdown(md).unwrap();
    m.tokenize_with(None);
    assert_eq!(
        values(&m, r#"//token[:: = "here"] | %(::cite)"#),
        [r#"%(cite = @("The Play"; "Act One"; "Scene II"))"#]
    );
    assert_eq!(
        values(&m, r#"//token[:: = "Another"] | %(::cite)"#),
        [r#"%(cite = @("The Play"; "Act Two"))"#]
    );
    assert_eq!(
        values(&m, r#"//section[::lemma = "Act Two"] | %(::cite)"#),
        [r#"%(cite = @("The Play"; "Act Two"))"#]
    );
    assert_eq!(
        values(&m, r#"//section[::lemma = "The Play"] | %(::cite)"#),
        [r#"%(cite = @("The Play"))"#]
    );
    assert_eq!(values(&m, "^ | %(::cite)"), ["%(cite = @())"]);
    // every sentence: the headings', each under its own title, and
    // the two paragraphs'
    assert_eq!(
        values(&m, "//sentence | %(::cite) @| unique"),
        [
            r#"%(cite = @("The Play"))"#,
            r#"%(cite = @("The Play"; "Act One"))"#,
            r#"%(cite = @("The Play"; "Act One"; "Scene II"))"#,
            r#"%(cite = @("The Play"; "Act Two"))"#,
        ]
    );
    // no milestone in the document: neither property answers
    assert_eq!(
        values(&m, r#"//token[:: = "here"] | %(::milestone; ::milestones)"#),
        ["%(milestone = null; milestones = null)"]
    );
}

/// An inline-bodied note (at-usfm's `\f`, the `note` sim) is a
/// footnote: its body out of the prose under a `footnote` node,
/// the callout at its offset in the block; the corpus reading
/// tokenizes the body after the block that carries the callout
/// (a note is part of the text), and the note reads the milestone
/// its callout stands under.
#[test]
fn inline_notes_are_footnotes_not_prose() {
    let usfm = "\\id JHN\n\\c 3\n\\p\n\\v 16 For God so loved\\f + \\fr 3:16 \\ft The phrase is Greek.\\f* the world. \\v 17 God sent the Son.\n";
    let mut m = quarb_text_koine::parse_lit_xml_as_with(usfm, "usfm", Some("web")).unwrap();
    m.tokenize_with(None);
    // (the text's sentence; the note's stands outside it, and reads
    // the milestone its callout stands under)
    assert_eq!(
        values(&m, r#"//sentence[::milestone = "jhn.3.16"]::"#),
        ["For God so loved the world."]
    );
    assert_eq!(
        values(&m, r#"*//sentence[::milestone = "jhn.3.16"]::"#),
        ["For God so loved the world.", "3:16 The phrase is Greek."]
    );
    assert_eq!(values(&m, "//*<noteref>->footnote @| count"), ["1"]);
    // (the edge leaves the token the callout follows, `loved`)
    assert_eq!(
        values(
            &m,
            r#"//token<noteref>[::milestone = "jhn.3.16"] | %(w = ::; note = ->footnote::)"#
        ),
        [r#"%(w = "loved"; note = "3:16 The phrase is Greek.")"#]
    );
    // The note stands outside the tree (ruling 2026-11-27): its
    // tokens are no part of the text's, they are counted from one
    // inside the note, and they read the callout's milestone. (They
    // followed the callout's block in the document's own count.) A
    // note stands outside the tree and no section encloses it: its
    // own `::cite`, and that of what it holds, is null (the user's
    // words of 2026-11-27: "Note's own ::cite is null").
    assert_eq!(values(&m, r#"//token[:: = "phrase"] @| count"#), ["0"]);
    assert_eq!(values(&m, r#"*//token[:: = "phrase"] @| count"#), ["1"]);
    assert_eq!(
        values(&m, r#"*//token[:: = "phrase"] | %(::milestone; ::cite)"#),
        [r#"%(milestone = "jhn.3.16"; cite = null)"#]
    );
    assert_eq!(
        values(&m, "*//footnote | %(::milestone; ::cite)"),
        [r#"%(milestone = "jhn.3.16"; cite = null)"#]
    );
    // (thirteen in the text: the book's name from the `\id` line,
    // then the two verses' twelve)
    assert_eq!(values(&m, "//token @| count"), ["13"]);
    assert_eq!(values(&m, r#"//token[:: = "Son"]:::n"#), ["12"]);
    assert_eq!(values(&m, "*//footnote//token[1]:::n"), ["1"]);
    assert_eq!(
        values(&m, r#"//token[:: = "loved"] | %(::milestone; ::cite)"#),
        [r#"%(milestone = "jhn.3.16"; cite = @())"#]
    );
    // The text level reads the same file through the same importer.
    let t = quarb_text_koine::parse_xml_as(usfm, "usfm").unwrap();
    assert_eq!(values(&t, "//paragraph<noteref>->footnote @| count"), ["1"]);
    assert_eq!(
        values(&t, r#"//paragraph[:: *= "loved"]::"#),
        ["For God so loved the world. God sent the Son."]
    );
}

/// A callout keeps its place under every source this producer
/// reads: the number of characters of its block's prose before it,
/// the count of a token's offsets and of `substr` (the user's words
/// of 2026-11-27: "The offset is necessary to show the exact location
/// within the line or paragraph, just make sure it is the same offset
/// that substr uses"). An inline-bodied note (USFM's `\f`) had it, in
/// bytes; a declared deixis (TEI, FictionBook, an atrep document, a
/// Markdown import) had none. In a lemma, a hypograph or a cell the
/// callout still keeps none: that text is not its block's own.
#[test]
fn a_callout_keeps_its_place_in_characters() {
    // each callout's edge: the note it leads to, its place, the
    // node it leaves
    const PLACES: &str = "//*<deixis> | .from(:name) | ->* | %(::onym; at = $-::at; $.from)";
    // the prose of the block before the callout: under the text
    // reading the edge leaves the block, under one that holds
    // tokens the token the callout follows
    const BEFORE: &str = "//*<deixis> | .t(::) | ->* | .at($-::at) | $.t | substr(..($.at))";
    const BEFORE_LIT: &str =
        "//*<deixis> | .t(/../..::) | ->* | .at($-::at) | $.t | substr(..($.at))";
    // (white space the source doubles is folded before the count)
    let tei = r#"<TEI xmlns="http://www.tei-c.org/ns/1.0"><text><body>
<p>Μῆνιν  ἄειδε<note place="foot">On the wrath.</note> θεὰ Πηληϊάδεω Ἀχιλῆος</p>
<p>οὐλομένην<note place="foot">Accursed.</note>, ἣ μυρί᾽ Ἀχαιοῖς ἄλγε᾽ ἔθηκε</p>
</body></text></TEI>"#;
    let fb2 = r##"<FictionBook xmlns="http://www.gribuser.ru/xml/fictionbook/2.0" xmlns:l="http://www.w3.org/1999/xlink">
<body><section><title><p>Глава первая</p></title>
<p>Мой дядя<a l:href="#n1" type="note">[1]</a> самых честных правил</p>
</section></body>
<body name="notes"><section id="n1"><title><p>1</p></title><p>Примечание о дяде.</p></section></body>
</FictionBook>"##;
    let usfm =
        "\\id JHN\n\\c 1\n\\p\n\\v 1 Ἐν ἀρχῇ\\f + \\fr 1:1 \\ft In the beginning.\\f* ἦν ὁ λόγος\n";
    for (source, kind, places, before, word) in [
        (
            tei,
            "tei",
            vec![
                r#"%(onym = "n1"; at = 11; from = "paragraph")"#,
                r#"%(onym = "n2"; at = 9; from = "paragraph")"#,
            ],
            vec!["Μῆνιν ἄειδε", "οὐλομένην"],
            vec!["ἄειδε", "οὐλομένην"],
        ),
        (
            fb2,
            "fb2",
            vec![r#"%(onym = "n1"; at = 8; from = "paragraph")"#],
            vec!["Мой дядя"],
            vec!["дядя"],
        ),
        (
            usfm,
            "usfm",
            vec![r#"%(onym = "note-1"; at = 7; from = "paragraph")"#],
            vec!["Ἐν ἀρχῇ"],
            vec!["ἀρχῇ"],
        ),
    ] {
        let text = quarb_text_koine::parse_xml_as(source, kind).unwrap();
        assert_eq!(values(&text, PLACES), places, "{kind}");
        assert_eq!(values(&text, BEFORE), before, "{kind}");
        let mut lit = quarb_text_koine::parse_lit_xml_as(source, kind).unwrap();
        lit.tokenize_with(None);
        let of_tokens: Vec<String> = places
            .iter()
            .map(|p| p.replace("\"paragraph\"", "\"token\""))
            .collect();
        assert_eq!(values(&lit, PLACES), of_tokens, "lit {kind}");
        assert_eq!(values(&lit, BEFORE_LIT), before, "lit {kind}");
        // the word each callout follows is the node its edge leaves,
        // and ends where the callout stands
        assert_eq!(values(&lit, "//*<deixis>::"), word, "lit {kind}");
        assert_eq!(
            values(&lit, "//*<deixis>:::end"),
            values(&lit, "//*<deixis>->* | $-::at"),
            "lit {kind}"
        );
    }
    // an atrep document's own deixis, and one note cited twice
    assert_eq!(
        values(
            &mount(),
            "//*<noteref> | .t(::) | ->footnote | .at($-::at) | $.t | substr(..($.at))"
        ),
        ["The emus advanced on the wheat districts."]
    );
    let twice = quarb_text_koine::parse_markdown(
        "First[^1] and second[^1] in one paragraph.\n\n[^1]: The text of the note.\n",
    )
    .unwrap();
    assert_eq!(
        values(&twice, PLACES),
        [
            r#"%(onym = "1"; at = 5; from = "paragraph")"#,
            r#"%(onym = "1"; at = 16; from = "paragraph")"#,
        ]
    );
}

/// A callout has a place wherever it stands but in a table's header
/// (the user's ruling of 2026-11-27: "accept it for the table case,
/// but I don't see why headings should be affected"): in a heading,
/// in a block's hypograph, in a table's cell, counted in characters
/// of the block's prose. The koine producer kept none there: a TEI
/// or FictionBook heading's callout answered no `at`, and one in a
/// hypograph or a cell was filed with none on whatever flow block
/// stood before. A caption's and a header cell's are the table's,
/// with no place, a header cell being no node.
#[test]
fn a_callout_keeps_its_place_in_a_heading_a_hypograph_and_a_cell() {
    const EDGES: &str = "//*<deixis> | .from(:name) | ->* | %(::onym; at = $-::at; $.from)";
    let parts = "@@@!litogramma\n\n\
        @#() Catalogue@^(h) of ships\nSing, goddess@^(p), the wrath.\n\n\
        @\"\nThey can face machine guns.\n\"@ An observer@^(q) said\n\n\
        @+ Books@^(cap)\n@+=\n@+:\nTitle@^(hc)\n:+@\n@+:\nLines\n:+@\n=+@\n\
        @+-\n@+:\nИлиада@^(c)\n:+@\n@+:\n15693\n:+@\n-+@\n+@\n#@(cat)\n\n\
        @^\nNote h.\n^@(h)\n\n@^\nNote p.\n^@(p)\n\n@^\nNote q.\n^@(q)\n\n\
        @^\nNote cap.\n^@(cap)\n\n@^\nNote hc.\n^@(hc)\n\n@^\nNote c.\n^@(c)\n";
    let m = parse_str(parts, Path::new(".")).unwrap();
    assert_eq!(
        values(&m, EDGES),
        [
            r#"%(onym = "h"; at = 9; from = "section")"#,
            r#"%(onym = "p"; at = 13; from = "paragraph")"#,
            r#"%(onym = "q"; at = 39; from = "blockquote")"#,
            r#"%(onym = "hc"; at = null; from = "ordered-list")"#,
            r#"%(onym = "cap"; at = null; from = "ordered-list")"#,
            r#"%(onym = "c"; at = 13; from = "unordered-item")"#,
        ]
    );
    // the prose before each that has a place: the hypograph closes
    // its block's prose, a cell reads with its column's name
    assert_eq!(
        values(
            &m,
            "//*<deixis> | .t(::) | ->* | .at($-::at) | [$.at != null] | $.t | substr(..($.at))"
        ),
        [
            "Catalogue",
            "Sing, goddess",
            "They can face machine guns.\nAn observer",
            "Title: Илиада",
        ]
    );
    // with tokens the edge leaves the token the callout follows, in
    // the heading and the cell too; a hypograph holds none
    let mut lit = quarb_text_koine::parse_lit_str(parts, Path::new(".")).unwrap();
    lit.tokenize_with(None);
    assert_eq!(
        values(
            &lit,
            "//*<deixis> | .from(:name) | .w(::) | ->* | [$-::at != null] | %(::onym; $.from; $.w)"
        ),
        [
            r#"%(onym = "h"; from = "token"; w = "Catalogue")"#,
            r#"%(onym = "p"; from = "token"; w = "goddess")"#,
            r#"%(onym = "q"; from = "blockquote"; w = "They can face machine guns.
An observer said")"#,
            r#"%(onym = "c"; from = "token"; w = "Илиада")"#,
        ]
    );
    // a heading under the two XML sources that had none
    let tei = r#"<TEI xmlns="http://www.tei-c.org/ns/1.0"><text><body><div>
<head>Catalogue<note place="foot">A note on the heading.</note> of ships</head>
<p>Sing, goddess, the wrath.</p></div></body></text></TEI>"#;
    let t = quarb_text_koine::parse_xml_as(tei, "tei").unwrap();
    assert_eq!(
        values(&t, EDGES),
        [r#"%(onym = "n1"; at = 9; from = "section")"#]
    );
    let mut l = quarb_text_koine::parse_lit_xml_as(tei, "tei").unwrap();
    l.tokenize_with(None);
    assert_eq!(values(&l, "//*<noteref>::"), ["Catalogue"]);
}

/// TEI's `<choice>` (at-aphanes' paradosis): the regularized
/// reading is the prose, the original the `choice` span's
/// `::original`, so a token under it answers both.
#[test]
fn lit_choice_keeps_the_original_beside_the_reading() {
    let tei = r##"<TEI xmlns="http://www.tei-c.org/ns/1.0">
<text><body>
<p><choice><orig>Ye olde</orig><reg>The old</reg></choice> lady pulled her spectacles down.</p>
</body></text></TEI>"##;
    let mut m = quarb_text_koine::parse_lit_xml_as(tei, "tei").unwrap();
    m.tokenize_with(None);
    assert_eq!(
        values(&m, "//paragraph[1]::"),
        ["The old lady pulled her spectacles down."]
    );
    assert_eq!(
        values(&m, "*//choice | %(t = ::; ::paradosis)"),
        ["%(t = \"The old\"; paradosis = \"Ye olde\")"]
    );
    assert_eq!(values(&m, "//token[::paradosis]::"), ["The", "old"]);
    // The text level keeps the reading and drops the pair.
    let t = quarb_text_koine::parse_xml_as(tei, "tei").unwrap();
    assert_eq!(
        values(&t, "//paragraph[1]::"),
        ["The old lady pulled her spectacles down."]
    );
}

/// A TEI speech carries its speaker pointer in the dialogue lemma
/// (`<sp who>` → `@: @?:(id)PREFIX`), so under the literary
/// reading the speech answers `::prosopon` and reaches its
/// character by key; a speech with a printed prefix and no
/// pointer keeps the bare lemma and links by a cast pattern on
/// the prefix, the implicit form.
#[test]
fn lit_tei_speech_keys_its_speaker() {
    let tei = r##"<TEI xmlns="http://www.tei-c.org/ns/1.0">
<text><body>
<div type="act"><head>ACT I</head>
<div type="scene"><head>SCENE I</head>
<sp who="#barnardo"><speaker>BARNARDO.</speaker><p>Who’s there?</p></sp>
<sp><speaker>FRANCISCO.</speaker><p>Nay, answer me.</p></sp>
<sp who="#voice"><speaker>A VOICE.</speaker><p>Within.</p></sp>
</div></div>
</body></text></TEI>"##;
    let mut m = quarb_text_koine::parse_lit_xml_as(tei, "tei").unwrap();
    m.tokenize_with(None);
    assert_eq!(
        values(&m, "//SPEECH::lemma"),
        ["BARNARDO.", "FRANCISCO.", "A VOICE."]
    );
    assert_eq!(
        values(&m, "//SPEECH[::prosopon]::prosopon"),
        ["barnardo", "voice"]
    );
    assert_eq!(
        values(&m, "//SPEECH::"),
        ["Who’s there?", "Nay, answer me.", "Within."]
    );
    let dir = std::env::temp_dir().join(format!("quarb-sp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let csv = dir.join("cast.csv");
    std::fs::write(
        &csv,
        "id,pattern,name\nbarnardo,^(BARNARDO|Barnardo)\\.?$,Barnardo\nfrancisco,^(FRANCISCO|Francisco)\\.?$,Francisco\n",
    )
    .unwrap();
    let rows = quarb_text::CastRow::read_csv(csv.to_str().unwrap()).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    m.apply_cast(&rows);
    // the pointer links Barnardo by key, the prefix links
    // Francisco by pattern, and the voice names a character the
    // table does not declare
    assert_eq!(
        values(&m, "//SPEECH | %(l = ::lemma; c = ->character::onym)"),
        [
            "%(l = \"BARNARDO.\"; c = \"barnardo\")",
            "%(l = \"FRANCISCO.\"; c = \"francisco\")",
            "%(l = \"A VOICE.\"; c = null)"
        ]
    );
}

/// The gazetteer: a places table declares `place`
/// nodes as a cast table declares characters; a word token a
/// row's pattern matches answers `::chora` and reaches the place
/// as `->place`, the place its mentions as `<-place`, and the
/// row's other columns are the place's fields.
#[test]
fn lit_places_table_declares_the_gazetteer() {
    let tei = r##"<TEI xmlns="http://www.tei-c.org/ns/1.0">
<text><body>
<div type="chapter"><head>I</head>
<p>We sailed from New York and came to Gibraltar; Paris was far off.</p>
<p>Paris at last. Paris!</p>
</div>
</body></text></TEI>"##;
    let mut m = quarb_text_koine::parse_lit_xml_as(tei, "tei").unwrap();
    m.tokenize_with(None);
    let dir = std::env::temp_dir().join(format!("quarb-places-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let csv = dir.join("places.csv");
    std::fs::write(
        &csv,
        "id,pattern,name,country,lat,lon\nnew-york,^New York$,New York,United States,40.71,-74.01\nparis,^Paris$,Paris,France,48.86,2.35\n",
    )
    .unwrap();
    let rows = quarb_text::CastRow::read_csv(csv.to_str().unwrap()).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    m.apply_places(&rows);
    assert_eq!(
        values(&m, "//place | %(::onym; ::country; n = (<-place @| count))"),
        [
            "%(onym = \"new-york\"; country = \"United States\"; n = 1)",
            "%(onym = \"paris\"; country = \"France\"; n = 3)"
        ]
    );
    assert_eq!(values(&m, r#"//token[::chora = "paris"] @| count"#), ["3"]);
    assert_eq!(
        values(&m, "//token[:: = \"Gibraltar\"] | ->place @| count"),
        ["0"]
    );
    assert_eq!(
        values(
            &m,
            "//paragraph | %(where = (//token[::chora] | %(p = ->place::lemma) | :p @| unique @| join(\", \")))"
        ),
        ["%(where = \"New York, Paris\")", "%(where = \"Paris\")"]
    );
}

/// A cite monosim opening an endo-diaphane annotates the span:
/// one mark, the key as `::target`, the span's text as
/// `::locator`; a bare cite has none. The span's text is prose,
/// the key is not.
#[test]
fn cite_span_carries_its_locator() {
    let atd = "\
@@@!litogramma

The poem begins in a dark wood @@.@>[(alighieri1791)ch. 15.@@ and Persia was vast \
@@.@>[(herodotus)I.1.@@, as every schoolboy knows @>[(twain1876).
";
    let m = quarb_text_koine::parse_str(atd, std::path::Path::new(".")).unwrap();
    assert_eq!(
        values(&m, "//cit::target"),
        ["alighieri1791", "herodotus", "twain1876"]
    );
    assert_eq!(values(&m, "//cit[::locator]::locator"), ["ch. 15", "I.1"]);
    assert_eq!(values(&m, "//cit[!::locator]::target"), ["twain1876"]);
    assert_eq!(
        values(&m, "//paragraph::"),
        [
            "The poem begins in a dark wood ch. 15 and Persia was vast I.1, as every schoolboy knows twain1876."
        ]
    );
}

/// Headings are sentences everywhere (the ruling of 2026-10-09):
/// every heading gets one derived sentence under its node, before
/// the content, counted in sequence; `:::at` and `:::end` are
/// character coordinates in the block's text. (A title the document
/// only declares is none: ruling 2026-11-15.)
#[test]
fn headings_are_sentences_and_coordinates_survive_resegmentation() {
    let md = "# The Play\n\nA word here. Another one!\n\n## Act Two\n\nLast words.\n";
    let mut m = quarb_text_koine::parse_markdown(md).unwrap();
    m.tokenize_with(None);
    assert_eq!(
        values(&m, "//sentence | ::"),
        [
            "The Play",
            "A word here.",
            "Another one!",
            "Act Two",
            "Last words."
        ]
    );
    assert_eq!(values(&m, "//sentence:::n"), ["1", "2", "3", "4", "5"]);
    assert_eq!(values(&m, "//section[1]/sentence[1]::"), ["The Play"]);
    assert_eq!(values(&m, "//sentence[3]:::at"), ["13"]);
    assert_eq!(values(&m, "//sentence[3]:::end"), ["25"]);
    // Trimmed at both ends: end - at is the character count.
    assert_eq!(values(&m, "//sentence[2]:::end"), ["12"]);
    assert_eq!(values(&m, "//sentence[3]/token[2]:::at"), ["21"]);
    assert_eq!(values(&m, "//sentence[3]/token[2]:::end"), ["24"]);
    assert_eq!(values(&m, "//token @| count"), ["14"]);
}

/// A given segmentation: the `.sentences` file's lines aligned to
/// the text, whitespace-insensitively, headings as lines; the two
/// refusals name the line and the block.
#[test]
fn a_sentences_file_gives_the_segmentation() {
    let md = "# The Play\n\nA word here. Another\none!\n\n## Act Two\n\nLast words.\n";
    let mut m = quarb_text_koine::parse_markdown(md).unwrap();
    m.tokenize_given("The Play\nA word here. Another one!\n\nAct Two\nLast words.\n")
        .unwrap();
    assert_eq!(
        values(&m, "//sentence | ::"),
        [
            "The Play",
            "A word here. Another one!",
            "Act Two",
            "Last words."
        ]
    );
    assert_eq!(values(&m, "//sentence[2]/token @| count"), ["7"]);
    let mut m = quarb_text_koine::parse_markdown(md).unwrap();
    let err = m
        .tokenize_given("The Play\nA word there.\nAct Two\nLast words.\n")
        .unwrap_err();
    assert!(err.starts_with("sentences line 2 does not match"), "{err}");
    assert!(err.contains("A word here."), "{err}");
    let mut m = quarb_text_koine::parse_markdown(md).unwrap();
    let err = m
        .tokenize_given("The Play\nA word here. Another one!\n")
        .unwrap_err();
    assert!(err.contains("ends before"), "{err}");
    assert!(err.contains("/section/section"), "{err}");
    let mut m = quarb_text_koine::parse_markdown(md).unwrap();
    let err = m
        .tokenize_given("The Play\nA word here. Another one!\nAct Two\nLast words.\nMore.\n")
        .unwrap_err();
    assert!(err.contains("line 5"), "{err}");
}

/// A vocabulary that keeps what the document declares in a header
/// element of its own (TEI's `teiHeader`, FictionBook's
/// `description`, DocBook's root `info`, JATS's `front`): the header
/// is the record `::head` on the document node and no part of the
/// text (ruling 2026-11-14). The title, the author and the abstract
/// were paragraphs of the text.
#[test]
fn a_header_element_is_the_head_and_no_part_of_the_text() {
    let tei = r#"<TEI xmlns="http://www.tei-c.org/ns/1.0">
<teiHeader><fileDesc>
<titleStmt><title>The Histories</title><author>Herodotus</author></titleStmt>
<publicationStmt><p>An example.</p></publicationStmt>
<sourceDesc><p>From the Oxford text.</p></sourceDesc>
</fileDesc></teiHeader>
<text><body>
<div><head>Book One</head><p>These are the researches of Herodotus.</p></div>
</body></text></TEI>"#;
    let m = quarb_text_koine::parse_xml_as(tei, "tei").unwrap();
    assert_eq!(
        values(&m, "::head"),
        [r#"%(title = "The Histories"; author = "Herodotus")"#]
    );
    assert_eq!(values(&m, "::head:title"), ["The Histories"]);
    assert_eq!(
        values(&m, "^ | %(::title; ::author)"),
        [r#"%(title = "The Histories"; author = "Herodotus")"#]
    );
    assert_eq!(
        values(&m, "//paragraph::"),
        ["These are the researches of Herodotus."]
    );
    assert_eq!(values(&m, "/*:name"), ["section"]);
    // the literary reading reads the same header
    let l = quarb_text_koine::parse_lit_xml_as(tei, "tei").unwrap();
    assert_eq!(values(&l, "::head:author"), ["Herodotus"]);
    assert_eq!(values(&l, "//title @| count"), ["0"]);

    // JATS: the article's title, its authors and its abstract
    let jats = r#"<article>
<front><article-meta><title-group><article-title>On the Nile</article-title></title-group>
<contrib-group><contrib contrib-type="author"><name><surname>Herodotus</surname><given-names>H.</given-names></name></contrib></contrib-group>
<abstract><p>The river rises in summer.</p></abstract></article-meta></front>
<body><sec><title>The flood</title><p>It begins at the solstice.</p></sec></body>
</article>"#;
    let m = quarb_text_koine::parse_xml_as(jats, "jats").unwrap();
    assert_eq!(
        values(&m, "::head"),
        [
            r#"%(title = "On the Nile"; author = "H. Herodotus"; abstract = "The river rises in summer.")"#
        ]
    );
    // the abstract under its own name, and as the curated description
    assert_eq!(values(&m, "::description"), ["The river rises in summer."]);
    assert_eq!(values(&m, "//paragraph::"), ["It begins at the solstice."]);

    // DocBook: the ROOT's info alone; a division's own info title is
    // its heading and stays in the text
    let docbook = r#"<article xmlns="http://docbook.org/ns/docbook" version="5.0">
<info><title>The Histories</title></info>
<section><info><title>Clio</title></info><para>These are the researches.</para></section>
<section><title>Euterpe</title><para>On Egypt.</para></section>
</article>"#;
    let m = quarb_text_koine::parse_xml_as(docbook, "docbook").unwrap();
    assert_eq!(values(&m, "::head"), [r#"%(title = "The Histories")"#]);
    assert_eq!(values(&m, "//section::lemma"), ["Clio", "Euterpe"]);
    assert_eq!(
        values(&m, "//paragraph::"),
        ["These are the researches.", "On Egypt."]
    );

    // a native document writes its title line in its own text: it
    // is in the head AND stays where the author put it
    let native = "@@@!koine\n\n@=() The war\n\nThe emus advanced.\n";
    if let Ok(m) = quarb_text_koine::parse_str(native, std::path::Path::new(".")) {
        if values(&m, "::head:title") == ["The war"] {
            assert_eq!(values(&m, "//paragraph @| count"), ["2"]);
        }
    }
}

/// A drama speech is a node that holds what the speech holds
/// (the user's ruling of 2026-11-26: "all it takes is take
/// litogramma's structure and map it directly onto the arbor
/// model"): its paragraphs, a block stage direction inside it, a
/// verse; its printed prefix is its lemma and out of its prose, its
/// speaker's id (`who`) its own. The three shapes atrep's TEI import
/// hands over: a direction inside a speech, a speech of bare lines
/// (the verse speech), a verse between two paragraphs of one
/// speech. (The speech was its first paragraph relabelled and the
/// rest plain siblings; a verse speech was a `verse` with the
/// speaker as its lemma and among its words, and its `who` fell on
/// the next speech.)
#[test]
fn a_speech_holds_its_paragraphs_its_verse_and_its_directions() {
    let tei = r##"<TEI xmlns="http://www.tei-c.org/ns/1.0">
<text><body>
<div type="scene"><head>SCENE IV. A plain in Denmark.</head>
<sp who="#rosencrantz"><speaker>ROSENCRANTZ</speaker><p>Will’t please you go, my lord?</p></sp>
<sp who="#hamlet"><speaker>HAMLET</speaker><p>I’ll be with you straight. Go a little before.</p><stage>Exeunt all but Hamlet.</stage><p>How all occasions do inform against me, And spur my dull revenge.</p></sp>
<stage>Exit.</stage>
<sp who="#hamlet"><speaker>HAMLET</speaker><l>To be, or not to be, that is the question:</l><l>Whether ’tis nobler in the mind to suffer</l></sp>
<sp who="#ophelia"><speaker>OPHELIA</speaker><p>Pray you, let’s have no words of this.</p><lg><l>Tomorrow is Saint Valentine’s day,</l><l>All in the morning betime,</l></lg><p>Indeed la, I’ll make an end on’t.</p></sp>
</div>
</body></text></TEI>"##;
    let m = quarb_text_koine::parse_lit_xml_as(tei, "tei").unwrap();
    // four speeches, each with its prefix and its speaker
    assert_eq!(
        values(&m, "//SPEECH | %(::lemma; ::prosopon)"),
        [
            r#"%(lemma = "ROSENCRANTZ"; prosopon = "rosencrantz")"#,
            r#"%(lemma = "HAMLET"; prosopon = "hamlet")"#,
            r#"%(lemma = "HAMLET"; prosopon = "hamlet")"#,
            r#"%(lemma = "OPHELIA"; prosopon = "ophelia")"#
        ]
    );
    // what each holds, in order; the direction after the second
    // speech stands in the scene
    assert_eq!(
        values(&m, "//SPEECH | (/* | :name @| join(\" \"))"),
        [
            "paragraph",
            "paragraph paragraph paragraph",
            "poetry",
            "paragraph poetry paragraph"
        ]
    );
    assert_eq!(
        values(&m, "//SPEECH/paragraph<stage-direction>::"),
        ["Exeunt all but Hamlet."]
    );
    assert_eq!(
        values(&m, "/section/paragraph<stage-direction>::"),
        ["Exit."]
    );
    // a speech's text is what it holds, the direction inside it
    // too, and never its prefix
    assert_eq!(
        values(&m, "//SPEECH[2]::"),
        [
            "I’ll be with you straight. Go a little before.\nExeunt all but Hamlet.\nHow all \
          occasions do inform against me, And spur my dull revenge."
        ]
    );
    // the verse speech: a speech that holds a verse with no lemma
    assert_eq!(
        values(
            &m,
            "//SPEECH[3]/poetry | %(::lemma; lines = (//line @| count))"
        ),
        ["%(lemma = null; lines = 2)"]
    );
    assert_eq!(
        values(&m, "//SPEECH[3]::"),
        ["To be, or not to be, that is the question:\nWhether ’tis nobler in the mind to suffer"]
    );
    // the spoken words of a speech leave the directions out by the
    // trait; a word answers the speech's speaker through its block
    let mut m = m;
    m.tokenize_with(None);
    assert_eq!(values(&m, "//SPEECH[2]//token<word> @| count"), ["25"]);
    assert_eq!(
        values(
            &m,
            "//SPEECH[2]/paragraph<!stage-direction>//token<word> @| count"
        ),
        ["21"]
    );
    // the speaker's words by their own trait: a paragraph that wears
    // no sim of its own, and a verse (the verse speech's, and one
    // between two paragraphs); the directions wear theirs
    assert_eq!(
        values(&m, "//SPEECH | (/*<SPOKEN> | :name @| join(\" \"))"),
        [
            "paragraph",
            "paragraph paragraph",
            "poetry",
            "paragraph poetry paragraph"
        ]
    );
    assert_eq!(
        values(&m, "//SPEECH[2]/*<SPOKEN>//token<word> @| count"),
        ["21"]
    );
    assert_eq!(
        values(&m, "//paragraph<stage-direction><SPOKEN> @| count"),
        ["0"]
    );
    assert_eq!(
        values(&m, r#"//token<word>[::prosopon = "hamlet"] @| count"#),
        ["43"]
    );
    assert_eq!(
        values(&m, r#"//token<word>[::prosopon = "ophelia"] @| count"#),
        ["25"]
    );
    // the text level reads the same blocks, and leaves out what is
    // unseen
    let t = quarb_text_koine::parse_xml_as(tei, "tei").unwrap();
    assert_eq!(
        values(&t, "//SPEECH | (/* | :name @| join(\" \"))"),
        [
            "paragraph",
            "paragraph paragraph paragraph",
            "poetry",
            "paragraph poetry paragraph"
        ]
    );
    assert_eq!(
        values(&t, "//SPEECH::lemma"),
        ["ROSENCRANTZ", "HAMLET", "HAMLET", "OPHELIA"]
    );
    assert_eq!(values(&t, "//SPEECH[::prosopon] @| count"), ["0"]);
    // (no trait from a sim is worn outside the literary reading)
    assert_eq!(values(&t, "//*<SPOKEN> @| count"), ["0"]);
    assert_eq!(values(&t, "//poetry[::lemma] @| count"), ["0"]);
}

/// A note's body is an aside in the stream: a chapter marker met
/// after the paragraph that holds a footnote stands at the end of
/// that paragraph, and leads on to the text of its chapter. (It was
/// filed at the end of the note's body, and its edge led into the
/// note: four of the 900 milestones of a gospel.)
#[test]
fn a_chapter_marker_after_a_footnote_leads_into_the_text() {
    let usfm = "\\id JHN\n\\h John\n\\c 3\n\\p\n\\v 36 The wrath of God remains.\\f + \\fr 3:36 \\ft Or, disobeys.\\f*\n\\c 4\n\\p\n\\v 1 The Lord knew.\n";
    let m = quarb_text_koine::parse_lit_xml_as_with(usfm, "usfm", Some("web")).unwrap();
    assert_eq!(
        values(&m, "*//web/* | %(::value; to = (->milestone::))"),
        [
            r#"%(value = "jhn.3"; to = "The wrath of God remains.")"#,
            r#"%(value = "jhn.3.36"; to = "The wrath of God remains.")"#,
            r#"%(value = "jhn.4"; to = "The Lord knew.")"#,
            r#"%(value = "jhn.4.1"; to = "The Lord knew.")"#,
        ]
    );
    assert_eq!(values(&m, "*//footnote//*[<-milestone] @| count"), ["0"]);
    let mut m = quarb_text_koine::parse_lit_xml_as_with(usfm, "usfm", Some("web")).unwrap();
    m.tokenize_with(None);
    assert_eq!(
        values(&m, "*//web/* | %(::value; to = (->milestone::))"),
        [
            r#"%(value = "jhn.3"; to = "The")"#,
            r#"%(value = "jhn.3.36"; to = "The")"#,
            r#"%(value = "jhn.4"; to = "The")"#,
            r#"%(value = "jhn.4.1"; to = "The")"#,
        ]
    );
    assert_eq!(
        values(
            &m,
            r#"//token[:: = "The"] | (<-milestone::value @| join(" "))"#
        ),
        ["jhn.3 jhn.3.36", "jhn.4 jhn.4.1"]
    );
    // the note is still reached by its callout, and holds no milestone
    assert_eq!(
        values(
            &m,
            "//token->footnote | %(t = ::; n = (//token[<-milestone] @| count))"
        ),
        [r#"%(t = "3:36 Or, disobeys."; n = 0)"#]
    );
}

/// A token of a stored tier (a CoNLL-U annotation's) is reached back
/// by the spans that cover it, beside its dependents: the reverse of
/// a span's `->token`, on the tier the source declares as on the one
/// the reading computes.
#[test]
fn a_stored_tiers_token_is_reached_back_by_its_spans() {
    let tei = r##"<TEI xmlns="http://www.tei-c.org/ns/1.0">
<text><body>
<p>She cried <said who="#polly">Tom</said> twice.</p>
</body></text></TEI>"##;
    let conllu = "# text = She cried Tom twice.\n\
                  1\tShe\tshe\tPRON\t_\t_\t2\tnsubj\t_\t_\n\
                  2\tcried\tcry\tVERB\t_\t_\t0\troot\t_\t_\n\
                  3\tTom\tTom\tPROPN\t_\t_\t2\tobj\t_\t_\n\
                  4\ttwice\ttwice\tADV\t_\t_\t2\tadvmod\t_\tSpaceAfter=No\n\
                  5\t.\t.\tPUNCT\t_\t_\t2\tpunct\t_\t_\n\n";
    let mut m = quarb_text_koine::parse_lit_xml_as(tei, "tei").unwrap();
    m.annotate_conllu(conllu).unwrap();
    assert_eq!(values(&m, "*//quotation->token::"), ["Tom"]);
    assert_eq!(
        values(&m, "*//quotation | %(s = (->start::); e = (->end::))"),
        [r#"%(s = "Tom"; e = "twice")"#]
    );
    assert_eq!(
        values(&m, r#"//token[:: = "Tom"]<-start | :name"#),
        ["quotation"]
    );
    assert_eq!(
        values(&m, r#"//token[:: = "Tom"]<-token | %(:name; ::prosopon)"#),
        [r#"%(name = "quotation"; prosopon = "polly")"#]
    );
    assert_eq!(values(&m, "//token[<-token]::"), ["Tom"]);
    // its dependents reach it as before
    assert_eq!(
        values(&m, r#"//token[:: = "cried"]<-head:: @| join(" ")"#),
        ["She Tom twice ."]
    );
    assert_eq!(
        values(&m, r#"//token[:: = "cried"]<-token @| count"#),
        ["0"]
    );
}

/// A span's end is the token that follows its last, as a milestone's
/// place is: the first token of the next block where the span closes
/// its own, and the span's own block where no token follows at all
/// (a milestone nothing follows leads to its own block).
#[test]
fn a_spans_end_is_the_token_that_follows_it() {
    let tei = r##"<TEI xmlns="http://www.tei-c.org/ns/1.0">
<text><body>
<p>He said <said who="#tom">“Aunt!”</said></p>
<p>She came.</p>
<p>And <said who="#tom">“Polly!”</said></p>
</body></text></TEI>"##;
    let mut m = quarb_text_koine::parse_lit_xml_as(tei, "tei").unwrap();
    m.tokenize_with(None);
    assert_eq!(
        values(
            &m,
            "*//quotation | %(t = ::; s = (->start::); e = (->end | :name); to = (->end::))"
        ),
        [
            r#"%(t = "“Aunt!”"; s = "“"; e = "token"; to = "She")"#,
            r#"%(t = "“Polly!”"; s = "“"; e = "paragraph"; to = "And “Polly!”")"#,
        ]
    );
    assert_eq!(values(&m, r#"//token[:: = "She"]<-end::"#), ["“Aunt!”"]);
}
