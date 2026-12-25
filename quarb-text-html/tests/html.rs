//! End-to-end tests: queries run through the engine against a
//! realistic page lowered to the text level.

use quarb_text::TextModel;

const DOC: &str = r##"<!doctype html>
<html lang="en">
  <head><title>Site</title><style>p { color: red }</style></head>
  <body>
    <nav>Menu Home About</nav>
    <header>Site chrome</header>
    <main>
      <h1>Guide</h1>
      <p>Intro paragraph with <a href="/x">a link</a>.</p>
      <div class="wrap">
        <h2>Usage</h2>
        <p>Use it.</p>
      </div>
      <blockquote><p>Quoted wisdom.</p><footer>— Sage</footer></blockquote>
      <ul>
        <li>alpha</li>
        <li>beta <ul><li>beta-child</li></ul></li>
      </ul>
      <ol start="3">
        <li>third</li>
        <li>fourth</li>
      </ol>
      <pre><code class="language-rust">fn main() {}</code></pre>
      <table>
        <caption>Crew</caption>
        <thead><tr><th>Name</th><th>Role</th></tr></thead>
        <tbody>
          <tr><td>Alice</td><td>captain</td></tr>
          <tr><td>Bob</td><td></td></tr>
        </tbody>
      </table>
      <script>alert("soup")</script>
    </main>
    <footer>copyright</footer>
  </body>
</html>"##;

fn model() -> TextModel {
    quarb_text_html::parse(DOC)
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

/// Soup — nav, header, footer, script, style, head — leaves no
/// trace in the document prose.
#[test]
fn soup_is_dropped() {
    let prose = values("::").remove(0);
    for soup in ["Menu", "Site chrome", "alert", "copyright", "color"] {
        assert!(!prose.contains(soup), "soup {soup:?} leaked into {prose:?}");
    }
}

/// Flat h1/h2 derive enclosing sections — the h2 inside a
/// transparent div still sections.
#[test]
fn sections_nest_through_wrappers() {
    assert_eq!(values("/section::lemma"), vec!["Guide"]);
    assert_eq!(values("/section/section::lemma"), vec!["Usage"]);
    assert_eq!(values("/section/section:::level"), vec!["2"]);
}

/// Inline markup flattens into paragraph prose.
#[test]
fn inline_flattens() {
    assert_eq!(
        values("/section/paragraph::"),
        vec!["Intro paragraph with a link."]
    );
}

/// The blockquote's trailing footer is its attribution.
#[test]
fn blockquote_attribution() {
    assert_eq!(values("//blockquote::hypograph"), vec!["— Sage"]);
    assert_eq!(values("//blockquote/paragraph::"), vec!["Quoted wisdom."]);
}

/// Real lists and their nesting; the ordered list keeps its start.
#[test]
fn lists() {
    assert_eq!(
        values("/section/section/unordered-list/unordered-item::"),
        vec!["alpha", "beta\nbeta-child"]
    );
    // Document order: the ol (start=3), then the table's rows.
    assert_eq!(values("//ordered-item::taxis"), vec!["3", "4", "1", "2"]);
}

/// Fenced code becomes a verbatim block with its language.
#[test]
fn verbatim() {
    assert_eq!(values("//verbatim:::lang"), vec!["rust"]);
    assert_eq!(values("//verbatim::"), vec!["fn main() {}"]);
}

/// The table denormalizes: `<table>`-traited ordered list, caption
/// as lemma, `Header: value` cells, empty cell skipped.
/// A callout is filed on the block it stands in, at its place: the
/// number of characters of the block's prose before it, as a token's
/// offsets and `substr` count (the user's words of 2026-11-27: "The
/// offset is necessary to show the exact location within the line or
/// paragraph, just make sure it is the same offset that substr
/// uses"). The HTML reader kept no place. It also closed a run of
/// bare text at a callout, so a `div` of text read as two paragraphs
/// around its noteref, and it dropped a table cell's callout with the
/// cell's markup, leaving the note cited by nothing. A cell's callout
/// is the cell's; a header cell is no node, and its callout is the
/// table's, with no place.
#[test]
fn a_callout_is_filed_on_its_own_block_at_its_place() {
    let m = quarb_text_html::parse(
        r##"<html><body>
<p>Μῆνιν  ἄειδε<a role="doc-noteref" href="#n1">1</a> θεὰ
 Πηληϊάδεω.</p>
<div>οὐλομένην<a role="doc-noteref" href="#n2">2</a>, ἣ μυρί᾽ Ἀχαιοῖς</div>
<ul><li>πολλὰς δ᾽ ἰφθίμους<a role="doc-noteref" href="#n3">3</a> ψυχὰς</li></ul>
<table><tr><th>work<a role="doc-noteref" href="#n6">6</a></th><th>lines</th></tr>
<tr><td>Илиада<a role="doc-noteref" href="#n4">4</a></td><td>15693</td></tr>
<tr><th>Одиссея</th><td>12109<a role="doc-noteref" href="#n7">7</a></td></tr></table>
<h2>Сон<a role="doc-noteref" href="#n5">5</a> в руку</h2>
<p>After.</p>
<aside role="doc-footnote" id="n1">On the wrath.</aside>
<aside role="doc-footnote" id="n2">Accursed.</aside>
<aside role="doc-footnote" id="n3">Many.</aside>
<aside role="doc-footnote" id="n4">The Iliad.</aside>
<aside role="doc-footnote" id="n5">A dream.</aside>
<aside role="doc-footnote" id="n6">A header's.</aside>
<aside role="doc-footnote" id="n7">The Odyssey.</aside>
</body></html>"##,
    );
    let on = |q: &str| -> Vec<String> {
        match quarb::run(q, &m).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
            quarb::QueryResult::Nodes(_) => panic!("expected values"),
        }
    };
    assert_eq!(
        on("//*<deixis> | .from(:name) | ->* | %(::onym; at = $-::at; $.from)"),
        [
            r#"%(onym = "n1"; at = 11; from = "paragraph")"#,
            r#"%(onym = "n2"; at = 9; from = "paragraph")"#,
            r#"%(onym = "n3"; at = 18; from = "unordered-item")"#,
            // (the table stands before its cells)
            r#"%(onym = "n6"; at = null; from = "ordered-list")"#,
            r#"%(onym = "n4"; at = 12; from = "unordered-item")"#,
            // (the row's header `Одиссея` is a cell of its own in a
            // table that has a header row, so the count stands in the
            // cell `lines: 12109`; the header was taken for the label
            // of that cell, `Одиссея: 12109`, and the place was 14)
            r#"%(onym = "n7"; at = 12; from = "unordered-item")"#,
            r#"%(onym = "n5"; at = 3; from = "section")"#,
        ]
    );
    // the prose before each that has a place; a cell reads with its
    // column's name or its row's label, and is counted so
    assert_eq!(
        on("//*<deixis> | .t(::) | ->* | .at($-::at) | [$.at != null] | $.t | substr(..($.at))"),
        [
            "Μῆνιν ἄειδε",
            "οὐλομένην",
            "πολλὰς δ᾽ ἰφθίμους",
            "work: Илиада",
            "lines: 12109",
            "Сон",
        ]
    );
    // the `div` is one paragraph
    assert_eq!(
        on("//paragraph::"),
        [
            "Μῆνιν ἄειδε θεὰ Πηληϊάδεω.",
            "οὐλομένην, ἣ μυρί᾽ Ἀχαιοῖς",
            "After."
        ]
    );
    assert_eq!(on("*//footnote<note> @| count"), ["7"]);
    assert_eq!(on("//*<undef-ref> @| count"), ["0"]);
}

#[test]
fn table_denormalizes() {
    assert_eq!(values("//*<tabula>::lemma"), vec!["Crew"]);
    assert_eq!(
        values("//*<tabula>//unordered-item::"),
        vec!["Name: Alice", "Role: captain", "Name: Bob"]
    );
    assert_eq!(nodes("//*<tabula>").len(), 1);
}

/// The round trip: render the text-level reading to HTML, re-parse
/// it, and the reading is unchanged — flat headings re-derive the
/// same sections, the footer round-trips as the attribution.
#[test]
fn html_round_trips() {
    use quarb::ArborAdapter as _;
    let m = model();
    let html = quarb_text::render_node(&m, m.root(), quarb_text::Render::Html);
    let m2 = quarb_text_html::parse(&html);
    // Not compared: `//paragraph::` — the table's caption re-parses
    // as a caption paragraph (the rendered denormalization IS a
    // paragraph + list); the prose (`::`) stays identical.
    for q in [
        "//section::lemma",
        "//blockquote::hypograph",
        "//ordered-item::taxis",
        "//verbatim:::lang",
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

/// A Wikipedia-style infobox: leading lone th = the table's title
/// (lemma), row labels carry onto their values, a mid-table lone
/// th stays a bare subheading line.
#[test]
fn infobox_row_labels() {
    let m = quarb_text_html::parse(
        r#"<table class="infobox">
        <tbody>
        <tr><th colspan="2">Emu War</th></tr>
        <tr><td colspan="2">A man holding an emu</td></tr>
        <tr><th>Date</th><td>2 November 1932</td></tr>
        <tr><th colspan="2">Belligerents</th></tr>
        <tr><th>Result</th><td>Emu victory</td></tr>
        </tbody></table>"#,
    );
    let vals = |q: &str| match quarb::run(q, &m).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        _ => panic!("expected values"),
    };
    assert_eq!(vals("//*<tabula>::lemma"), vec!["Emu War"]);
    assert_eq!(
        vals("//*<tabula>//unordered-item::"),
        vec![
            "A man holding an emu",
            "Date: 2 November 1932",
            "Belligerents",
            "Result: Emu victory",
        ]
    );
}

fn vals(model: &TextModel, query: &str) -> Vec<String> {
    match quarb::run(query, model).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    }
}

/// A `dl` mounts as a list whose items carry `::lemma` — dt is
/// property projection, dd is content; dl/dt/dd itself is just
/// HTML's serialization of "items with lemmas".
#[test]
fn definition_lists_mount_as_lemma_items() {
    let m = quarb_text_html::parse(
        r#"<dl>
             <dt>Emu</dt>
             <dd>A large flightless bird.</dd>
             <dt>Lewis gun</dt>
             <dt>Machine gun</dt>
             <dd>The army's contribution.</dd>
             <dd>Mounted on a truck.</dd>
           </dl>"#,
    );
    assert_eq!(
        vals(&m, "//unordered-item::lemma"),
        vec!["Emu", "Lewis gun, Machine gun"]
    );
    assert_eq!(
        vals(&m, "//unordered-item[::lemma = \"Emu\"]::"),
        vec!["Emu: A large flightless bird."]
    );
    // Two dds fold into the one item, space-joined like li text;
    // the lemma joins inline.
    assert_eq!(
        vals(&m, "//unordered-item[::lemma == (/Lewis/)]::"),
        vec!["Lewis gun, Machine gun: The army's contribution. Mounted on a truck."]
    );
}

/// The infobox dialect: a row's `th` label becomes the value
/// cell's `::lemma`, addressable without a regex.
#[test]
fn row_label_tables_carry_lemmas() {
    let m = quarb_text_html::parse(
        r#"<table>
             <tr><th colspan="2">Emu War</th></tr>
             <tr><th>Location</th><td>Campion</td></tr>
             <tr><th>Result</th><td>Emu victory</td></tr>
           </table>"#,
    );
    assert_eq!(vals(&m, "//*<tabula>::lemma"), vec!["Emu War"]);
    assert_eq!(
        vals(&m, "//*<cell>[::lemma = \"Result\"]::"),
        vec!["Result: Emu victory"]
    );
    assert_eq!(
        vals(&m, "//*<row>[::taxis = 1]/*/*::lemma"),
        vec!["Location"]
    );
}

/// The declared note vocabularies: a noteref callout
/// declares no family and takes its body's; endnote-typed bodies
/// land in the endnote family, footnote-typed in the footnote one.
#[test]
fn note_vocabularies_carry_their_families() {
    let m = quarb_text_html::parse(
        r##"<p>The plan<a epub:type="noteref" href="#en1">1</a>
             held.
             The field<a role="doc-noteref" href="#fn1">2</a> did not.</p>
           <aside epub:type="endnote" id="en1"><p>Filed with the ministry.</p></aside>
           <aside epub:type="footnote" id="fn1"><p>At Campion.</p></aside>"##,
    );
    // marker digits stay out of the prose
    assert_eq!(
        vals(&m, "/paragraph::"),
        ["The plan held. The field did not."]
    );
    // each callout took its resolved body's family
    assert_eq!(
        vals(&m, "//*<deixis>->endnote::"),
        ["Filed with the ministry."]
    );
    assert_eq!(vals(&m, "//*<deixis>->footnote::"), ["At Campion."]);
    // (one note of each family: a note is one node, its body)
    assert_eq!(vals(&m, "*//endnote @| count"), ["1"]);
    assert_eq!(vals(&m, "*//footnote @| count"), ["1"]);
    // <note> marks the two bodies, whichever family
    assert_eq!(vals(&m, "*//*<note> @| count"), ["2"]);
    assert_eq!(vals(&m, "//*<undef-ref> @| count"), ["0"]);
}

/// EPUB's `marginalia` word (the one declared sidenote-like
/// vocabulary in HTML space) lands in the aside family: the
/// element's flow position becomes the insertion-point deixis,
/// the body goes to the document end, and no `<note>` — content,
/// not apparatus. Tufte-style CLASSES stay unread: guessing.
#[test]
fn marginalia_is_the_aside_family() {
    let m = quarb_text_html::parse(
        r##"<p>The advance stalled at the fence line.</p>
           <aside epub:type="marginalia"><p>See the map.</p></aside>
           <p>A second push<a epub:type="noteref" href="#mg">2</a> followed.</p>
           <aside epub:type="marginalia" id="mg"><p>Contested figure.</p></aside>
           <div class="sidenote">A Tufte class, left unread as apparatus.</div>"##,
    );
    // (the second aside pointed at twice: one thread per arrival)
    assert_eq!(
        vals(&m, "//*<deixis>->aside::"),
        ["See the map.", "Contested figure.", "Contested figure."]
    );
    // the id-less aside anchors where it stood
    assert_eq!(
        vals(&m, r#"/aside[::onym = "m1"]<-aside::"#),
        ["The advance stalled at the fence line."]
    );
    // the cited one resolves the noteref through the open family
    assert_eq!(vals(&m, r#"/aside[::onym = "mg"]<-aside @| count"#), ["2"]);
    assert_eq!(vals(&m, "*//*<note> @| count"), ["0"]);
    // the Tufte class is ordinary prose, not an aside
    assert_eq!(vals(&m, "//aside @| count"), ["2"]);
    assert_eq!(vals(&m, "//*<asideref>->aside @| count"), ["3"]);
    assert_eq!(vals(&m, "//*<undef-ref> @| count"), ["0"]);
}

// ---------------------------------------------------------------
// Declared identity: what the head says lands on the document.

const META_DOC: &str = r##"<!doctype html>
<html lang="en">
  <head>
    <title>Quarb — Capsa: The Data a Query Carries</title>
    <link rel="canonical" href="https://quarb.org/capsa.html">
    <meta name="description" content="The register and the marks">
    <meta name="keywords" content="capsa, register, Execution Model">
    <meta name="author" content="The Quarb Project">
    <meta property="og:type" content="article">
    <meta property="article:section" content="Data Model">
    <meta property="article:tag" content="marks">
    <meta property="article:published_time" content="2026-09-05T10:00:00Z">
    <script type="application/ld+json">
    {"@context": "https://schema.org", "@type": "TechArticle",
     "headline": "Capsa", "keywords": ["capsa", "topic"],
     "author": {"@type": "Organization", "name": "The Quarb Project"}}
    </script>
  </head>
  <body>
    <main>
      <h1>Capsa</h1>
      <p>The capsule of state. See <a rel="tag" href="/tags/context">context</a>.</p>
    </main>
  </body>
</html>"##;

#[test]
fn head_declarations_land_on_the_document() {
    use quarb::{ArborAdapter, Value};
    let m = quarb_text_html::parse(META_DOC);
    let root = m.root();
    // The curated core: tags as traits, in trait spelling; the
    // category too.
    let traits = m.traits(root);
    for t in [
        "tag:capsa",
        "tag:register",
        "tag:Execution-Model",
        "tag:marks",
        "tag:topic",
        "tag:context",
        "category:Data-Model",
    ] {
        assert!(
            traits.contains(&t.to_string()),
            "missing trait {t} in {traits:?}"
        );
    }
    assert_eq!(
        m.property(root, "tags"),
        Some(Value::list(
            [
                "capsa",
                "register",
                "Execution Model",
                "topic",
                "marks",
                "context"
            ]
            .iter()
            .map(|s| Value::Str(s.to_string()))
            .collect()
        ))
    );
    assert_eq!(
        m.property(root, "category"),
        Some(Value::Str("Data Model".into()))
    );
    assert_eq!(
        m.property(root, "description"),
        Some(Value::Str("The register and the marks".into()))
    );
    assert_eq!(
        m.property(root, "author"),
        Some(Value::Str("The Quarb Project".into()))
    );
    assert_eq!(
        m.property(root, "title"),
        Some(Value::Str("Quarb — Capsa: The Data a Query Carries".into()))
    );
    assert!(matches!(
        m.property(root, "published"),
        Some(Value::Instant { .. })
    ));
    // The lossless layer: `::head`, the record of every declaration
    // under its own name (ruling 2026-11-14); a JSON-LD block is one
    // nested record under `ld`, as it is written.
    let Some(Value::Record(head)) = m.property(root, "head") else {
        panic!("a page's head is a record");
    };
    let field = |name: &str| head.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
    assert_eq!(field("og:type"), Some(Value::Str("article".into())));
    assert_eq!(
        field("article:section"),
        Some(Value::Str("Data Model".into()))
    );
    assert_eq!(field("lang"), Some(Value::Str("en".into())));
    assert_eq!(
        field("canonical"),
        Some(Value::Str("https://quarb.org/capsa.html".into()))
    );
    assert_eq!(field("schema:@type"), None, "no flattened JSON-LD names");
    let Some(Value::Record(block)) = field("ld") else {
        panic!("the JSON-LD block is a record");
    };
    let of = |r: &[(String, Value)], name: &str| {
        r.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
    };
    assert_eq!(of(&block, "@type"), Some(Value::Str("TechArticle".into())));
    let Some(Value::Record(author)) = of(&block, "author") else {
        panic!("the block's author is a record");
    };
    assert_eq!(
        of(&author, "name"),
        Some(Value::Str("The Quarb Project".into()))
    );
    // three colons are the reader's own facts: a declared name
    // asked for there answers nothing
    assert_eq!(m.metadata(root, "og:type"), None);
    // Sections are untouched: no page traits leak onto them.
    let section = m.children(root)[0];
    assert!(!m.traits(section).contains(&"tag:capsa".to_string()));
    assert!(
        !traits.contains(&"capsa".to_string()),
        "tags are namespaced"
    );
    // The prose is still the prose.
    assert_eq!(nodes_of(&m, "//section"), vec!["/section"]);
}

fn nodes_of(m: &TextModel, query: &str) -> Vec<String> {
    match quarb::run(query, m).unwrap() {
        quarb::QueryResult::Nodes(ns) => ns.into_iter().map(|n| m.locator(n)).collect(),
        quarb::QueryResult::Values(_) => panic!("expected nodes"),
    }
}

/// The document's declared identity through the query language:
/// the root is where a query starts, so a leading projection
/// reads the page itself.
#[test]
fn head_declarations_answer_queries() {
    let m = quarb_text_html::parse(META_DOC);
    let vals = |q: &str| match quarb::run(q, &m).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    };
    assert_eq!(vals("::category"), vec!["Data Model"]);
    // A declared name with a colon is quoted, like an XML
    // namespaced attribute: `::head:"og:type"`. The field heads the
    // expression, the root assumed.
    assert_eq!(vals("::head:\"og:type\""), vec!["article"]);
    assert_eq!(vals("^::head:\"article:section\""), vec!["Data Model"]);
    assert_eq!(vals("::head:ld:\"@type\""), vec!["TechArticle"]);
    assert_eq!(vals("::head:ld:author:name"), vec!["The Quarb Project"]);
    // the retired spelling answers null
    assert_eq!(vals(":::\"og:type\""), vec![""]);
}

/// Links into a document: the canonical URL is the base, a
/// section with an id links exactly, a paragraph below it adds a
/// text fragment, and `| link` packages title, href, and text.
#[test]
fn links_narrow_as_far_as_html_allows() {
    use quarb::{ArborAdapter, Value};
    let doc = r##"<!doctype html><html><head><title>Capsa</title>
<link rel="canonical" href="https://quarb.org/capsa.html"></head>
<body><main><h1>Capsa</h1><h2 id="marks">Marks</h2>
<p>A mark is a pocketed reference to a node, filed as the path passes it and recalled later by name or by position, the capsa's node store.</p>
<p>Short one.</p></main></body></html>"##;
    let m = quarb_text_html::parse(doc);
    let vals = |q: &str| match quarb::run(q, &m).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    };
    assert_eq!(
        m.property(m.root(), "href"),
        Some(Value::Str("https://quarb.org/capsa.html".into()))
    );
    assert_eq!(
        vals("//section[::lemma = \"Marks\"]::href"),
        vec!["https://quarb.org/capsa.html#marks"]
    );
    assert_eq!(
        vals("//section[::lemma = \"Marks\"]::anchor"),
        vec!["marks"]
    );
    assert_eq!(
        vals("//paragraph[1]::href"),
        vec![
            "https://quarb.org/capsa.html#marks:~:text=A%20mark%20is%20a%20pocketed%20reference,by%20position%2C%20the%20capsa%27s%20node%20store%2E"
        ]
    );
    assert_eq!(
        vals("//paragraph[2]::href"),
        vec!["https://quarb.org/capsa.html#marks:~:text=Short%20one%2E"]
    );
    assert_eq!(
        vals("//paragraph[2] | link"),
        vec![
            "%(title = \"Capsa\"; href = \"https://quarb.org/capsa.html#marks:~:text=Short%20one%2E\"; text = \"Short one.\")"
        ]
    );
    // A projected topic still links the section it came from.
    assert_eq!(
        vals("//section[::lemma = \"Marks\"]::lemma | link | :href"),
        vec!["https://quarb.org/capsa.html#marks"]
    );
    // No URL declared, no path given: nothing to link.
    let bare = quarb_text_html::parse("<h1>T</h1><p>x</p>");
    assert_eq!(bare.property(bare.root(), "href"), None);
    // A mount path stands in, and a non-HTML form links the document alone.
    let mut doc2 = quarb_text_html::parse("<h1>T</h1><h2 id=\"a\">A</h2><p>x</p>");
    doc2.set_document_path("/notes/page.html");
    assert_eq!(
        quarb::run("//paragraph::href", &doc2)
            .map(|r| format!("{r:?}"))
            .unwrap(),
        "Values([Str(\"/notes/page.html#a:~:text=x\")])"
    );
    let mut pdf = quarb_text_html::parse("<h1>T</h1><h2 id=\"a\">A</h2><p>x</p>");
    pdf.set_document_path("/notes/paper.pdf");
    assert_eq!(
        quarb::run("//paragraph::href", &pdf)
            .map(|r| format!("{r:?}"))
            .unwrap(),
        "Values([Str(\"/notes/paper.pdf\")])"
    );
}

/// A callout is never filed on a neighbouring block (the user's word
/// of 2026-11-27, "Perhaps that should be a general rule"). A heading
/// inside a quotation is a paragraph of it, and its callout stands
/// there at its place (it was filed on the block before the
/// quotation). A note marked in a table's caption is the table's, and
/// one marked in a `pre` the code block's, each with no place: both
/// were dropped with the markup, and the note read as cited by
/// nothing.
#[test]
fn a_callout_is_never_filed_on_a_neighbouring_block() {
    const EDGE: &str =
        "//*<noteref> | .from(:name) | .text(::) | ->footnote | %($.from; $.text; at = $-::at)";
    let on = |m: &TextModel, q: &str| -> Vec<String> {
        match quarb::run(q, m).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
            quarb::QueryResult::Nodes(ns) => ns
                .iter()
                .map(|n| quarb::ArborAdapter::name(m, *n).unwrap_or_default())
                .collect(),
        }
    };
    let note = r##"<aside epub:type="footnote" id="n1"><p>A note.</p></aside>"##;
    let mark = r##"<a epub:type="noteref" href="#n1">1</a>"##;
    let page =
        |body: &str| format!("<html><body><p>First paragraph.</p>{body}{note}</body></html>");
    // a heading inside a quotation
    let source = page(&format!(
        "<blockquote><h3>Catalogue{mark}</h3><p>Quoted text.</p></blockquote>"
    ));
    let m = quarb_text_html::parse(&source);
    assert_eq!(
        on(&m, EDGE),
        [r#"%(from = "paragraph"; text = "Catalogue"; at = 9)"#]
    );
    let mut m = quarb_text_html::parse(&source);
    m.tokenize();
    assert_eq!(
        on(&m, EDGE),
        [r#"%(from = "token"; text = "Catalogue"; at = 9)"#]
    );
    // a table's caption
    let m = quarb_text_html::parse(&page(&format!(
        "<table><caption>Ships{mark}</caption><tr><th>Who</th><th>Ships</th></tr>\
         <tr><td>Ajax</td><td>12</td></tr></table><p>Last paragraph.</p>"
    )));
    assert_eq!(on(&m, "//*<tabula><noteref>::lemma"), ["Ships"]);
    assert_eq!(
        on(&m, "//*<tabula> | ->footnote | %(at = $-::at)"),
        ["%(at = null)"]
    );
    assert_eq!(on(&m, "//paragraph<noteref> @| count"), ["0"]);
    // a code block
    let m = quarb_text_html::parse(&page(&format!(
        "<pre>ships = 12{mark}</pre><p>Last paragraph.</p>"
    )));
    assert_eq!(
        on(&m, EDGE),
        [r#"%(from = "verbatim"; text = "ships = 12"; at = null)"#]
    );
}

/// A callout that is a block by itself, a noteref between two
/// paragraphs, closes the block before it (the user's ruling of
/// 2026-11-27, the Readings: "its edge leaves that block's last
/// token, or the block where the reading holds no tokens, and its at
/// is the length of the block's prose"). It was filed on that block
/// with no place. Alone in an item it is the item's, as before.
#[test]
fn a_callout_alone_closes_the_block_before_it() {
    const EDGE: &str =
        "//*<noteref> | .from(:name) | .text(::) | ->footnote | %($.from; $.text; at = $-::at)";
    let on = |m: &TextModel, q: &str| -> Vec<String> {
        match quarb::run(q, m).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
            quarb::QueryResult::Nodes(ns) => ns
                .iter()
                .map(|n| quarb::ArborAdapter::name(m, *n).unwrap_or_default())
                .collect(),
        }
    };
    let source = r##"<html><body><h1>Ships</h1><p>First paragraph ends here.</p><a epub:type="noteref" href="#n1">1</a><p>Second paragraph starts here.</p><ul><li><a epub:type="noteref" href="#n2">2</a></li><li>Ajax</li></ul><aside epub:type="footnote" id="n1"><p>A note between the blocks.</p></aside><aside epub:type="footnote" id="n2"><p>A note alone in an item.</p></aside></body></html>"##;
    let m = quarb_text_html::parse(source);
    assert_eq!(
        on(&m, EDGE),
        [
            r#"%(from = "paragraph"; text = "First paragraph ends here."; at = 26)"#,
            r#"%(from = "unordered-item"; text = ""; at = null)"#,
        ]
    );
    let mut m = quarb_text_html::parse(source);
    m.tokenize();
    assert_eq!(
        on(&m, EDGE),
        [
            r#"%(from = "token"; text = "."; at = 26)"#,
            r#"%(from = "unordered-item"; text = ""; at = null)"#,
        ]
    );
}
