//! The web level over an in-memory store built from a handful of
//! pages: the tree, the declared identity, the links, the graft.

use quarb::{QueryResult, Value};
mod common;
use common::{page, site};
use quarb_web::{MemoryStore, PageFile, SiteInput, WebAdapter};

fn values(a: &WebAdapter<MemoryStore>, q: &str) -> Vec<Value> {
    match quarb::run(q, a).unwrap_or_else(|e| panic!("{q}: {e}")) {
        QueryResult::Values(v) => v,
        QueryResult::Nodes(n) => n.into_iter().map(|n| Value::Str(a.locator(n))).collect(),
    }
}

fn strs(a: &WebAdapter<MemoryStore>, q: &str) -> Vec<String> {
    values(a, q).into_iter().map(|v| v.to_string()).collect()
}

#[test]
fn the_tree_from_paths() {
    let a = site();
    assert_eq!(strs(&a, "//page @| count"), ["5"]);
    assert_eq!(strs(&a, "//dir::path"), ["guides"]);
    assert_eq!(
        strs(&a, "/sites/example.org/pages/guides/*::title"),
        ["Quarb for SQL users", "Quarb for jq users", "Notes"]
    );
    // Document order is the tree's pre-order, siblings by pagerank
    // descending (the most linked first), ties by name.
    assert_eq!(
        strs(&a, "//page::path"),
        [
            "index.html",
            "about.html",
            "guides/sql.html",
            "guides/jq.html",
            "guides/notes.html"
        ]
    );
    // A page answers to its stem as well as its file name.
    assert_eq!(
        strs(&a, "/sites/example.org/pages/guides/jq::title"),
        ["Quarb for jq users"]
    );
    assert_eq!(strs(&a, "/sites/*<site>::host"), ["example.org"]);
    assert_eq!(strs(&a, "/sites/example.org:::n-pages"), ["5"]);
}

#[test]
fn declared_identity() {
    let a = site();
    assert_eq!(strs(&a, "//page<tag:JSON> @| count"), ["2"]);
    assert_eq!(
        strs(&a, "//page<category:Guides>::title"),
        ["Quarb for SQL users", "Quarb for jq users", "Notes"]
    );
    assert_eq!(
        strs(&a, "//page[::category = \"Start\"]::path"),
        ["index.html", "about.html"]
    );
    // The canonical URL wins over the joined path; the rest join.
    assert_eq!(
        strs(&a, "/sites/example.org/pages/guides/jq::href"),
        ["https://example.org/guides/jq.html"]
    );
    assert_eq!(
        strs(&a, "/sites/example.org/pages/about.html::href"),
        ["https://example.org/about.html"]
    );
    // The address a stored page keeps of itself is the data's claim,
    // apart from the source, which is the mount's name and none here
    // (the user's rulings of 2026-12-05; until 0.78 the address
    // answered `:source`). The page's path in the store is its
    // identifier, as before.
    assert_eq!(
        strs(&a, "/sites/example.org/pages/about.html:claim"),
        ["https://example.org/about.html"]
    );
    assert_eq!(
        values(&a, "/sites/example.org/pages/about.html:source"),
        [Value::Null]
    );
    assert_eq!(
        strs(&a, "/sites/example.org/pages/about.html:dpid"),
        ["example.org/about.html"]
    );
    assert_eq!(
        strs(&a, "/sites/example.org/pages/index.html::description"),
        ["The front page"]
    );
    // Tags and categories are rows of their own containers.
    assert_eq!(strs(&a, "//tag::title"), ["JSON", "SQL", "jq"]);
    assert_eq!(strs(&a, "//category::title"), ["Guides", "Start"]);
    assert_eq!(
        strs(&a, "/sites/example.org/tags/JSON<-page::title"),
        ["Quarb for SQL users", "Quarb for jq users"]
    );
    assert_eq!(
        strs(&a, "/sites/example.org/pages/guides/jq->tag::title"),
        ["jq", "JSON"]
    );
    assert_eq!(
        strs(&a, "/sites/example.org/pages/guides/jq->category::title"),
        ["Guides"]
    );
}

#[test]
fn links_from_the_dom() {
    let a = site();
    // Every hyperlink of the body, li included, resolved; a
    // fragment lands on the node bearing the name inside the page
    // (`sql.html#joins` on its Joins section); self-links dropped.
    let targets = strs(&a, "/sites/example.org/pages/index.html->link");
    assert_eq!(targets.len(), 3, "{targets:?}");
    assert_eq!(targets[0], "/sites/example.org/pages/guides/jq.html");
    assert!(
        targets[1].starts_with("/sites/example.org/pages/guides/sql.html!"),
        "{targets:?}"
    );
    assert_eq!(targets[2], "/sites/example.org/pages/about.html");
    assert_eq!(
        strs(&a, "/sites/example.org/pages/guides/jq<-link::path"),
        ["index.html", "guides/sql.html"]
    );
    assert_eq!(strs(&a, "//page<orphan>::path"), ["guides/notes.html"]);
    // A link inside a heading counts (an index's `<h3><a href>`).
    assert_eq!(
        strs(&a, "/sites/example.org/pages/about.html<-link::path"),
        ["index.html", "guides/sql.html"]
    );
    assert_eq!(strs(&a, "//page[:::in-degree = 0]::title"), ["Notes"]);
    assert_eq!(
        strs(&a, "/sites/example.org/pages/guides/jq:::redlinks"),
        ["1"]
    );
    assert_eq!(
        strs(&a, "/sites/example.org/pages/guides/jq:::mutual-degree"),
        ["1"]
    );
    assert_eq!(
        strs(&a, "/sites/example.org/pages/index.html:::out-degree"),
        ["3"]
    );
    // Rank sums to one over the graph's nodes: the pages (a
    // category with no page of its own is a term, not a node).
    let total: f64 = values(&a, "//page:::pagerank")
        .iter()
        .map(|v| match v {
            Value::Float(f) => *f,
            _ => 0.0,
        })
        .sum();
    assert!((total - 1.0).abs() < 1e-9, "{total}");
}

#[test]
fn the_graft_and_the_prose_arrow() {
    let a = site();
    assert_eq!(
        strs(&a, "/sites/example.org/pages/guides/sql//section::lemma"),
        ["Quarb for SQL users", "Joins", "About"]
    );
    assert_eq!(strs(&a, "//page//paragraph @| count"), ["6"]);
    // A prose ref leaving its page lands on the page it names —
    // on the fragment's bearer when it names one.
    assert_eq!(
        strs(&a, "/sites/example.org/pages/index.html//paragraph//ref-->"),
        [
            "/sites/example.org/pages/guides/jq.html",
            "/sites/example.org/pages/guides/sql.html!/section/section"
        ]
    );
    assert_eq!(
        strs(&a, "/sites/example.org/pages/guides/sql//ref-->::title"),
        ["Quarb for jq users", "Home", "About"]
    );
    // The text level's deep link narrows through the page's URL.
    assert_eq!(
        strs(
            &a,
            "/sites/example.org/pages/guides/sql//section[::lemma = \"Joins\"]::href"
        ),
        ["https://example.org/guides/sql.html#joins"]
    );
    assert_eq!(
        strs(&a, "//page<tag:jq> | link"),
        [
            "%(title = \"Quarb for jq users\"; href = \"https://example.org/guides/jq.html\"; text = null)"
        ]
    );
    // Ascent from a graft node reaches the page, then its dir.
    assert_eq!(
        strs(
            &a,
            "/sites/example.org/pages/guides/sql//section[::lemma = \"Joins\"]\\\\<dir>::path"
        ),
        ["guides"]
    );
}

#[test]
fn a_model_alias_reaches_the_level_by_kind() {
    // `alias group category`: the written name is rewritten and
    // the level answers under its own rule — the kind name.
    let a = site();
    let model = quarb_model::parse_model("alias group category;\nalias <s/^tag://i>;").unwrap();
    let m = quarb_model::ModelAdapter::new(a, model);
    let got = match quarb::run("//group::title", &m).unwrap() {
        QueryResult::Values(v) => v.into_iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        _ => panic!("values"),
    };
    assert_eq!(got, ["Guides", "Start"]);
    let got = match quarb::run("//page<json> @| count", &m).unwrap() {
        QueryResult::Values(v) => v.into_iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        _ => panic!("values"),
    };
    assert_eq!(got, ["2"]);
}

#[test]
fn the_name_index_agrees_with_the_walk() {
    // `//page` through the store's rank order and through a model
    // layer that forces the walk (a name alias) must agree, order
    // included; the same for `//dir` and a subtree.
    let a = site();
    let model = quarb_model::parse_model("alias leaf page;").unwrap();
    let walked = quarb_model::ModelAdapter::new(site(), model);
    for q in [
        "//page::path",
        "//dir::path",
        "/sites/example.org/pages/guides//page::path",
        "//tag::title",
        "//page @| count",
    ] {
        let fast = strs(&a, q);
        let slow = match quarb::run(q, &walked).unwrap() {
            QueryResult::Values(v) => v.into_iter().map(|v| v.to_string()).collect::<Vec<_>>(),
            _ => panic!(),
        };
        assert_eq!(fast, slow, "{q}");
    }
}

#[test]
fn a_canonical_naming_another_page_is_not_this_pages_url() {
    // spec.html declares learn.html as its canonical: that is its
    // `->canonical` edge, not its identity; a link to /learn.html
    // lands on learn.html, and spec.html answers to its own path
    let files = vec![
        PageFile {
            path: "index.html".into(),
            html: page(
                "Home",
                "<link rel=\"canonical\" href=\"https://example.org/index.html\">",
                "<p>Start with <a href=\"/learn.html\">Learn</a> or the <a href=\"/spec.html\">spec</a>.</p>",
            ),
        },
        PageFile {
            path: "learn.html".into(),
            html: page(
                "Learn",
                "<link rel=\"canonical\" href=\"https://example.org/learn.html\">",
                "<p>Lessons.</p>",
            ),
        },
        PageFile {
            path: "spec.html".into(),
            html: page(
                "Specifications",
                "<link rel=\"canonical\" href=\"https://example.org/learn.html\">",
                "<p>The spec.</p>",
            ),
        },
    ];
    let a = WebAdapter::new(MemoryStore::build(
        SiteInput {
            base_url: "https://example.org/".into(),
            snapshot: None,
        },
        files,
    ));
    assert_eq!(
        strs(&a, "/sites/example.org/pages/index.html//ref-->::title"),
        ["Learn", "Specifications"]
    );
    assert_eq!(
        strs(&a, "/sites/example.org/pages/spec.html::href"),
        ["https://example.org/spec.html"]
    );
    assert_eq!(
        strs(&a, "/sites/example.org/pages/spec.html->canonical::path"),
        ["learn.html"]
    );
}

#[test]
fn base_href_moves_the_join_base() {
    let files = vec![
        PageFile {
            path: "wiki/Roma.html".into(),
            html: page(
                "Roma",
                "<base href=\"//example.org/wiki/\"><link rel=\"canonical\" href=\"https://example.org/wiki/Roma.html\">",
                "<p>See <a href=\"./Lazio.html\">Lazio</a>.</p>",
            ),
        },
        PageFile {
            path: "wiki/Lazio.html".into(),
            html: page(
                "Lazio",
                "<link rel=\"canonical\" href=\"https://example.org/wiki/Lazio.html\">",
                "<p>A region.</p>",
            ),
        },
    ];
    let a = WebAdapter::new(MemoryStore::build(
        SiteInput {
            base_url: String::new(),
            snapshot: None,
        },
        files,
    ));
    assert_eq!(
        strs(&a, "/sites/example.org/pages/wiki/Roma->link::title"),
        ["Lazio"]
    );
    assert_eq!(
        strs(&a, "/sites/example.org/pages/wiki/Roma//ref-->::title"),
        ["Lazio"]
    );
    assert_eq!(strs(&a, "/sites/*::host"), ["example.org"]);
}

/// Pages fetched under extension-less URLs (a site as its sitemap
/// names it) are pages, and links written either way meet: `/docs/`
/// with the directory's index, `/about` with an extension-less page.
#[test]
fn extensionless_pages_and_both_link_spellings() {
    use quarb_web::{MemoryStore, PageFile, SiteInput, WebAdapter};
    let files = vec![
        PageFile { path: "index.html".into(), html: r#"<title>Home</title><p><a href="/docs/">d</a> <a href="/about">a</a> <a href="/docs/intro/">i</a></p>"#.into() },
        PageFile { path: "about".into(), html: r#"<title>About</title><p><a href="/docs/index.html">d</a></p>"#.into() },
        PageFile { path: "docs/index.html".into(), html: r#"<title>Docs</title><p><a href="/about">a</a></p>"#.into() },
        PageFile { path: "docs/intro".into(), html: r#"<title>Intro</title><p>x</p>"#.into() },
        PageFile { path: "notes".into(), html: "plain text, not a page".into() },
    ];
    let store = MemoryStore::build(
        SiteInput {
            base_url: "https://x.example/".into(),
            snapshot: None,
        },
        files,
    );
    let a = WebAdapter::new(store);
    let values = |q: &str| -> Vec<String> {
        match quarb::run(q, &a).unwrap() {
            quarb::QueryResult::Values(v) => v.into_iter().map(|v| v.display_form()).collect(),
            quarb::QueryResult::Nodes(n) => n.into_iter().map(|n| a.locator(n)).collect(),
        }
    };
    assert_eq!(
        values("//page::path"),
        ["about", "index.html", "docs/index.html", "docs/intro"]
    );
    assert_eq!(
        values("//page[::path = \"about\"] | <-link::path"),
        ["index.html", "docs/index.html"]
    );
    assert_eq!(
        values("//page[::path = \"docs/index.html\"] | <-link::path"),
        ["about", "index.html"]
    );
    assert_eq!(
        values("//page[::path = \"docs/intro\"] | <-link::path"),
        ["index.html"]
    );
    assert_eq!(values("//page[:::redlinks > 0] @| count"), ["0"]);
}

#[test]
fn a_redirect_stub_stands_for_its_target() {
    use quarb_web::{MemoryStore, PageFile, SiteInput, WebAdapter};
    let mut files = common::files();
    files.push(PageFile {
        path: "spec/quarb-v1.0-draft.164.html".into(),
        html: common::page("The spec", "", "<p>The language.</p>"),
    });
    // a meta refresh, with the script browsers run (extension-less,
    // as quarb.org packs its stubs)
    files.push(PageFile {
        path: "spec/latest".into(),
        html: "<!doctype html><html><head><meta charset=\"utf-8\"><title>latest</title><meta http-equiv=\"refresh\" content=\"0; url=quarb-v1.0-draft.164.html\"><script>location.replace(\"quarb-v1.0-draft.164.html\" + location.hash)</script></head><body><p>Redirecting to <a href=\"quarb-v1.0-draft.164.html\">the spec</a>.</p></body></html>".into(),
    });
    // a script alone, with a site-absolute target
    files.push(PageFile {
        path: "guide/latest".into(),
        html: "<!doctype html><html><head><title>latest</title><script>\n  location.replace('/guides/jq.html' + location.hash);\n</script></head><body></body></html>".into(),
    });
    let hub_body = "<p>The entries of the reference, one per form, each a page of its own with the grammar it rests on, the commands it names and the recipe that shows it at work; find one by name below or read the list in the order of the specification.</p><ul><li><a href=\"entries/step.html\">step</a></li><li><a href=\"entries/group.html\">group</a></li></ul>";
    files.push(PageFile {
        path: "reference/index.html".into(),
        html: format!(
            "<!doctype html><html><head><title>Reference</title><script>var q = new URLSearchParams(location.search).get('entry'); if (q) location.replace('entries/' + q + '.html');</script></head><body>{hub_body}</body></html>"
        ),
    });
    let a = WebAdapter::new(MemoryStore::build(
        SiteInput {
            base_url: "https://example.org/".into(),
            snapshot: None,
        },
        files,
    ));
    // a redirect is no page: `//redirect` reaches the stubs, `//page`
    // leaves them out (spec: Quarb Readings, the web reading)
    assert_eq!(strs(&a, "//redirect @| count"), ["2"]);
    assert_eq!(strs(&a, "//page<redirect> @| count"), ["0"]);
    assert_eq!(
        strs(&a, "//redirect::path"),
        ["guide/latest", "spec/latest"]
    );
    assert_eq!(strs(&a, "//page[::path = \"spec/latest\"] @| count"), ["0"]);
    assert_eq!(strs(&a, "//redirect | :kind"), ["redirect", "redirect"]);
    assert_eq!(
        strs(&a, "/sites/example.org/pages/spec/latest->redirect::path"),
        ["spec/quarb-v1.0-draft.164.html"]
    );
    assert_eq!(
        strs(
            &a,
            "/sites/example.org/pages/spec/quarb-v1.0-draft.164.html<-redirect::path"
        ),
        ["spec/latest"]
    );
    assert_eq!(
        strs(&a, "/sites/example.org/pages/guide/latest->redirect::path"),
        ["guides/jq.html"]
    );
    // the stub's own text is no content: no links, no page in the graph
    assert_eq!(
        strs(&a, "/sites/example.org/pages/spec/latest->link @| count"),
        ["0"]
    );
    assert_eq!(
        strs(&a, "//redirect[:name = \"latest\"] | ->redirect:name"),
        ["jq.html", "quarb-v1.0-draft.164.html"]
    );
    // a hub whose script sends the browser on under a condition (a
    // find box deep-linking, old anchors forwarded) keeps its body
    // and stays a page — the Language Reference hub, not a stub
    assert_eq!(
        strs(
            &a,
            "/sites/example.org/pages/reference/index.html<redirect> @| count"
        ),
        ["0"]
    );
    assert_eq!(
        strs(
            &a,
            "/sites/example.org/pages/reference/index.html->redirect @| count"
        ),
        ["0"]
    );
    // an ordinary page is no redirect
    assert_eq!(
        strs(&a, "/sites/example.org/pages/about.html->redirect @| count"),
        ["0"]
    );
}

#[test]
fn a_link_to_a_redirect_lands_on_its_target() {
    use quarb_web::{MemoryStore, PageFile, SiteInput, WebAdapter};
    let mut files = common::files();
    files.push(PageFile {
        path: "spec/quarb-v1.0-draft.164.html".into(),
        html: common::page("The spec", "", "<p>The language.</p>"),
    });
    files.push(PageFile {
        path: "spec/latest".into(),
        html: "<!doctype html><html><head><meta charset=\"utf-8\"><title>latest</title><meta http-equiv=\"refresh\" content=\"0; url=quarb-v1.0-draft.164.html\"></head><body></body></html>".into(),
    });
    // two pages link to the stub, one to the spec itself
    files.push(PageFile {
        path: "a.html".into(),
        html: common::page("A", "", "<p>See <a href=\"spec/latest\">the spec</a>.</p>"),
    });
    files.push(PageFile {
        path: "b.html".into(),
        html: common::page("B", "", "<p>See <a href=\"/spec/latest\">the spec</a> and <a href=\"spec/quarb-v1.0-draft.164.html\">this draft</a>.</p>"),
    });
    let a = WebAdapter::new(MemoryStore::build(
        SiteInput {
            base_url: "https://example.org/".into(),
            snapshot: None,
        },
        files,
    ));
    // as a symlink resolves: the links land on the spec page, once
    // per linking page; the stub is on no path and has no backlink
    assert_eq!(
        strs(&a, "//page[::path = \"a.html\"] ->link::path"),
        ["spec/quarb-v1.0-draft.164.html"]
    );
    assert_eq!(
        strs(&a, "//page[::path = \"b.html\"] ->link::path"),
        ["spec/quarb-v1.0-draft.164.html"]
    );
    assert_eq!(
        strs(
            &a,
            "//page[::path = \"spec/quarb-v1.0-draft.164.html\"] <-link::path"
        ),
        ["a.html", "b.html"]
    );
    assert_eq!(
        strs(
            &a,
            "//page[::path = \"spec/quarb-v1.0-draft.164.html\"]:::in-degree"
        ),
        ["2"]
    );
    assert_eq!(strs(&a, "//redirect <-link @| count"), ["0"]);
    assert_eq!(
        strs(&a, "//redirect->redirect::path"),
        ["spec/quarb-v1.0-draft.164.html"]
    );
    assert_eq!(
        strs(
            &a,
            "//page[::path = \"spec/quarb-v1.0-draft.164.html\"] <-redirect::path"
        ),
        ["spec/latest"]
    );
    // the stub is no node of the page graph: no rank, no orphan
    assert_eq!(
        strs(&a, "//page[:::in-degree = 0]::path @| count"),
        strs(&a, "//page<orphan> @| count")
    );
    assert_eq!(strs(&a, "//redirect:::pagerank"), ["0.0"]);
}

#[test]
fn a_deep_trait_walk_prunes_below_the_pages_and_answers_the_same() {
    let a = site();
    // the hint skips the pages' documents when the walk seeks rows;
    // the answers are the naming rule's
    assert_eq!(strs(&a, "//<page> @| count"), strs(&a, "//page @| count"));
    assert_eq!(strs(&a, "//*<page>::path"), strs(&a, "//page::path"));
    assert_eq!(
        strs(&a, "/sites/example.org/pages//*<page> @| count"),
        strs(&a, "//page @| count")
    );
    assert_eq!(strs(&a, "//<dir>::path"), strs(&a, "//dir::path"));
    // a document kind sought keeps the whole walk
    assert_eq!(
        strs(&a, "//*<section> @| count"),
        strs(&a, "//section @| count")
    );
    assert_eq!(strs(&a, "//page//paragraph @| count"), ["6"]);
    // a negated trait keeps it too
    assert_eq!(
        strs(&a, "//*<!page> @| count"),
        strs(&a, "^ | (//* @| count) - (//page @| count)")
    );
}

#[test]
fn a_link_to_no_page_points_at_a_resource() {
    use quarb_web::{MemoryStore, PageFile, SiteInput, WebAdapter};
    // the spec hub links its PDF in the body, as does a second page;
    // a recipe page's PDF link sits in the frame (the footer) and does
    // not count; an external link leaves the site; a missing page
    // stays a redlink
    let mut files = common::files();
    // the spec hub carries every marker by hand: the PDF alternate,
    // the Russian edition, a breadcrumb list, a header nav, a footer
    files.push(PageFile {
        path: "spec.html".into(),
        html: common::page(
            "The spec",
            "<link rel=\"alternate\" type=\"application/pdf\" href=\"spec/quarb.pdf\"><link rel=\"alternate\" hreflang=\"ru\" href=\"https://example.ru/spec.html\"><link rel=\"canonical\" href=\"https://example.org/spec.html\"><script type=\"application/ld+json\">{\"@context\": \"https://schema.org\", \"@type\": \"BreadcrumbList\", \"itemListElement\": [{\"@type\": \"ListItem\", \"position\": 1, \"name\": \"Home\", \"item\": \"https://example.org/index.html\"}, {\"@type\": \"ListItem\", \"position\": 2, \"name\": \"Spec\", \"item\": \"https://example.org/spec.html\"}]}</script>",
            "<header><nav><a href=\"index.html\">Home</a> <a href=\"about.html\">About</a></nav></header><main><p>Read it as a <a href=\"spec/quarb.pdf\">PDF</a>, or the <a href=\"https://www.rfc-editor.org/rfc/rfc8259\">JSON RFC</a> it rests on; <a href=\"missing-page\">a page that is not there</a>.</p></main><footer><a href=\"recipes/book.pdf\">the book</a> <a href=\"about.html\">About</a></footer>",
        ),
    });
    files.push(PageFile {
        path: "recipes.html".into(),
        html: common::page(
            "Recipes",
            "",
            "<p>The <a href=\"spec/quarb.pdf\">spec PDF</a> and the <a href=\"recipes/book.pdf\">book</a>.</p>",
        ),
    });
    let a = WebAdapter::new(MemoryStore::build(
        SiteInput {
            base_url: "https://example.org/".into(),
            snapshot: None,
        },
        files,
    ));
    // a resource is not a page; `//resource` finds them, one per URL,
    // after every page in the document order (no pagerank), by name
    // — a same-site file's path, another host's URL
    assert_eq!(strs(&a, "//page @| count"), ["7"]);
    assert_eq!(
        strs(&a, "//resource::url"),
        [
            "https://example.ru/spec.html",
            "https://www.rfc-editor.org/rfc/rfc8259",
            "https://example.org/recipes/book.pdf",
            "https://example.org/spec/quarb.pdf"
        ]
    );
    assert_eq!(strs(&a, "//resource<pdf> @| count"), ["2"]);
    assert_eq!(
        strs(&a, "//resource<external>::url"),
        [
            "https://example.ru/spec.html",
            "https://www.rfc-editor.org/rfc/rfc8259"
        ]
    );
    // the pages linking a PDF, and the pages leaving the site
    assert_eq!(
        strs(&a, "//page[->link<pdf>]::title"),
        ["Recipes", "The spec"]
    );
    assert_eq!(strs(&a, "//page[->link<external>]::title"), ["The spec"]);
    // `<-link` from a resource: the frame's link does not count
    assert_eq!(
        strs(&a, "//resource[::path = \"recipes/book.pdf\"]<-link::title"),
        ["Recipes"]
    );
    assert_eq!(
        strs(&a, "//resource[::path = \"spec/quarb.pdf\"]<-link::title"),
        ["Recipes", "The spec"]
    );
    // the pagerank graph is pages alone; a missing page stays red
    assert_eq!(
        strs(&a, "//resource:::pagerank"),
        ["0.0", "0.0", "0.0", "0.0"]
    );
    assert_eq!(
        strs(&a, "/sites/example.org/pages/spec.html:::redlinks"),
        ["1"]
    );
    // the edges by role: the head's alternates, the crumbs, the
    // header nav and the footer each under their own label
    let spec = "/sites/example.org/pages/spec.html";
    assert_eq!(strs(&a, &format!("{spec}->pdf::path")), ["spec/quarb.pdf"]);
    assert_eq!(strs(&a, "//page[->pdf]::title"), ["The spec"]);
    assert_eq!(
        strs(&a, &format!("{spec}->altlang::url")),
        ["https://example.ru/spec.html"]
    );
    assert_eq!(
        strs(
            &a,
            &format!("{spec}->altlang[$-::hreflang = \"ru\"] @| count")
        ),
        ["1"]
    );
    assert_eq!(strs(&a, &format!("{spec}->canonical::path")), ["spec.html"]);
    // the crumb's position rides the edge: the step's own predicate
    // reads `$-`, the command after a plain step the plural `@-`
    assert_eq!(
        strs(&a, &format!("{spec}->breadcrumb[$-::position = 1]::path")),
        ["index.html"]
    );
    assert_eq!(
        strs(&a, &format!("{spec}->breadcrumb | @-::position")),
        ["1"]
    );
    assert_eq!(
        strs(&a, &format!("{spec}->navbar::path")),
        ["index.html", "about.html"]
    );
    assert_eq!(
        strs(&a, &format!("{spec}->footer::path")),
        ["recipes/book.pdf", "about.html"]
    );
    assert_eq!(
        strs(&a, &format!("{spec}->footer<pdf>::path")),
        ["recipes/book.pdf"]
    );
    // the content links alone are `->link`, and `<-navbar` tells the
    // chrome from the content on the pointed-at page
    assert_eq!(
        strs(&a, &format!("{spec}->link::path")),
        ["spec/quarb.pdf", "https://www.rfc-editor.org/rfc/rfc8259"]
    );
    assert_eq!(
        strs(&a, "/sites/example.org/pages/about.html<-navbar::path"),
        ["spec.html"]
    );
    assert_eq!(
        strs(&a, "/sites/example.org/pages/about.html<-footer::path"),
        ["spec.html"]
    );
    assert!(
        !strs(&a, "/sites/example.org/pages/about.html<-link::path")
            .contains(&"spec.html".to_string())
    );
}

#[test]
fn the_edge_inventory_reads_every_marker() {
    use quarb_web::{MemoryStore, PageFile, SiteInput, WebAdapter};
    // a page carrying the declared relations by hand: head links by
    // rel, an asset, an anchor with hints alone and one with a
    // relation, an aside, a table of contents, a fragment link into
    // a sibling page, Open Graph media, JSON-LD entities with ids
    let mut files = common::files();
    files.push(PageFile {
        path: "guides/intro.html".into(),
        html: common::page(
            "Intro",
            "<link rel=\"prev\" href=\"../index.html\"><link rel=\"next\" href=\"jq.html\"><link rel=\"author\" href=\"../about.html\"><link rel=\"license\" href=\"https://creativecommons.org/licenses/by/4.0/\"><link rel=\"stylesheet\" href=\"../style.css\"><link rel=\"icon\" href=\"../icon.png\"><meta property=\"og:image\" content=\"https://example.org/img/cover.png\"><meta property=\"article:author\" content=\"https://example.org/about.html\"><script type=\"application/ld+json\">{\"@context\": \"https://schema.org\", \"@type\": \"Article\", \"author\": {\"@type\": \"Person\", \"@id\": \"https://example.org/about.html\", \"name\": \"The author\"}, \"publisher\": {\"@type\": \"Organization\", \"name\": \"No id\"}, \"sameAs\": [\"https://github.com/example/intro\"], \"isPartOf\": \"https://example.org/guides/jq.html\"}</script>",
            "<nav aria-label=\"Table of contents\"><a href=\"#start\">Start</a></nav><main><h2 id=\"start\">Start</h2><p>See the <a href=\"jq.html#filters\">filters</a>, a <a href=\"https://spam.example/\" rel=\"nofollow ugc\">user link</a> and the <a href=\"sql.html\" rel=\"help\" title=\"the help\">help</a>.</p></main><aside><a href=\"notes.html\">Notes</a></aside>",
        ),
    });
    let a = WebAdapter::new(MemoryStore::build(
        SiteInput {
            base_url: "https://example.org/".into(),
            snapshot: None,
        },
        files,
    ));
    let intro = "/sites/example.org/pages/guides/intro.html";
    // the head's relations by name, the asset as a resource
    assert_eq!(strs(&a, &format!("{intro}->prev::path")), ["index.html"]);
    assert_eq!(
        strs(&a, &format!("{intro}->next::path")),
        ["guides/jq.html"]
    );
    assert_eq!(strs(&a, &format!("{intro}->author::path")), ["about.html"]);
    assert_eq!(
        strs(&a, &format!("{intro}->license::url")),
        ["https://creativecommons.org/licenses/by/4.0/"]
    );
    assert_eq!(
        strs(
            &a,
            &format!("{intro}->asset[$-::rel = \"stylesheet\"]::path")
        ),
        ["style.css"]
    );
    assert_eq!(
        strs(&a, &format!("{intro}->asset::path")),
        ["style.css", "icon.png"]
    );
    assert_eq!(strs(&a, &format!("{intro}->asset<png> @| count")), ["1"]);
    // an anchor's hints ride as properties, its relation labels it
    assert_eq!(
        strs(&a, &format!("{intro}->link[$-::nofollow]::url")),
        ["https://spam.example/"]
    );
    assert_eq!(
        strs(
            &a,
            &format!("{intro}->help[$-::text = \"help\" && $-::title = \"the help\"]::path")
        ),
        ["guides/sql.html"]
    );
    // the positions: the aside and the table of contents
    assert_eq!(
        strs(&a, &format!("{intro}->aside::path")),
        ["guides/notes.html"]
    );
    assert_eq!(strs(&a, &format!("{intro}->toc @| count")), ["1"]);
    // Open Graph and JSON-LD: edges named after the property
    assert_eq!(
        strs(&a, &format!("{intro}->image<png>::url")),
        ["https://example.org/img/cover.png"]
    );
    assert_eq!(strs(&a, &format!("{intro}->author::path @| count")), ["1"]);
    assert_eq!(
        strs(&a, &format!("{intro}->sameas<external> @| count")),
        ["1"]
    );
    assert_eq!(
        strs(&a, &format!("{intro}->ispartof::path")),
        ["guides/jq.html"]
    );
    assert_eq!(strs(&a, &format!("{intro}->publisher @| count")), ["0"]);
    // the pagerank graph is the content links alone
    assert_eq!(
        strs(&a, "/sites/example.org/pages/guides/sql.html:::in-degree"),
        ["2"]
    );
}

#[test]
fn redlinks_are_content_links_and_a_page_is_no_backlink_of_its_own() {
    // The chrome's links to routes a snapshot lacks (`/spec/latest`,
    // `/search.html`) are site furniture: no redlink on any page. A
    // body link to a missing page is one redlink however often the
    // body names it. A page's fragment links land on its sections
    // and never list the page among its own backlinks.
    let files = vec![
        PageFile {
            path: "index.html".into(),
            html: "<!doctype html><html><head><title>Home</title></head><body>\
                   <nav><a href=\"/spec/latest\">Spec</a> <a href=\"/search.html\">Search</a></nav>\
                   <main><h1>Home</h1><p>See <a href=\"/missing\">this</a> and <a href=\"/missing\">this</a> again, \
                   <a href=\"#here\">here</a>, <a href=\"/index.html#here\">also here</a>, \
                   and the <a href=\"about.html\">about page</a>.</p><h2 id=\"here\">Here</h2><p>Text.</p></main>\
                   <footer><a href=\"/spec/latest\">Spec</a></footer></body></html>"
                .into(),
        },
        PageFile {
            path: "about.html".into(),
            html: page("About", "", "<p>Back <a href=\"/\">home</a>.</p>"),
        },
    ];
    let a = WebAdapter::new(MemoryStore::build(
        SiteInput {
            base_url: "https://example.org/".into(),
            snapshot: None,
        },
        files,
    ));
    let index = "/sites/example.org/pages/index.html";
    assert_eq!(strs(&a, &format!("{index}:::redlinks")), ["1"]);
    assert_eq!(
        strs(&a, "/sites/example.org/pages/about.html:::redlinks"),
        ["0"]
    );
    // the chrome's rows are edges under their own labels, to the
    // resources the routes outside the snapshot stand for, not links
    assert_eq!(strs(&a, &format!("{index}->navbar @| count")), ["2"]);
    assert_eq!(
        strs(&a, &format!("{index}->navbar | :kind")),
        ["resource", "resource"]
    );
    assert_eq!(strs(&a, &format!("{index}->footer @| count")), ["1"]);
    assert_eq!(
        strs(&a, &format!("{index}->link | :kind")),
        ["section", "page"]
    );
    // backward: the about page only; the two fragment links are no
    // backlink of the page itself, and the count agrees with the degree
    assert_eq!(strs(&a, &format!("{index}<-link::path")), ["about.html"]);
    assert_eq!(strs(&a, &format!("{index}:::in-degree")), ["1"]);
    // forward and backward name the same thing: the section the
    // fragment links land on lists the page
    assert_eq!(
        strs(
            &a,
            &format!("{index}->link[:kind = \"section\"]<-link::path")
        ),
        ["index.html"]
    );
}

/// A page answers the length of its source as `:::size`, a quantity
/// in bytes as a file's is (the user's ruling of 2026-12-03): the
/// length handed over with the file where its source is not its
/// text (a file decoded from another encoding, an archive's member),
/// and the length of its text otherwise. A directory has none. The
/// name is `:::size` alone: a page's properties are its own data,
/// an open surface, so no `::size` reads it (ruling #29).
#[test]
fn a_page_answers_the_size_of_its_source() {
    let files = vec![
        PageFile {
            path: "index.html".into(),
            html: page("Commedia", "", "<p>Nel mezzo del cammin di nostra vita</p>"),
        },
        PageFile {
            path: "canti/inferno.html".into(),
            html: page("Inferno", "", "<p>ché la diritta via era smarrita</p>"),
        },
    ];
    let own = files[0].html.len();
    let mut sizes = std::collections::HashMap::new();
    sizes.insert("canti/inferno.html".to_string(), 215u64);
    let a = WebAdapter::new(MemoryStore::build_sized(
        SiteInput {
            base_url: "https://example.org/".into(),
            snapshot: None,
        },
        files,
        &sizes,
    ));
    assert_eq!(
        strs(&a, r#"//page[::path = "index.html"] | :::size"#),
        [format!("{own}_B")]
    );
    assert_eq!(
        strs(&a, r#"//page[::path = "canti/inferno.html"] | :::size"#),
        ["215_B"]
    );
    assert_eq!(
        strs(&a, "//page | :::size | type"),
        ["quantity", "quantity"]
    );
    assert_eq!(strs(&a, "//page[:::size = 215_B]::title"), ["Inferno"]);
    assert_eq!(
        strs(&a, "//page | :::size @| sum"),
        [format!("{}_B", own + 215)]
    );
    assert_eq!(
        strs(
            &a,
            r#"//page[::path = "canti/inferno.html"] | ::size | type"#
        ),
        ["null"]
    );
    // (a null prints empty here)
    assert_eq!(strs(&a, "//dir | :::size"), [""]);
    assert_eq!(strs(&a, "//dir | :::size | type"), ["null"]);
}

/// `:props` lists a site's and a page's own stored facts and `| %`
/// is the record of them (spec, Tables and Reshapes), each under the
/// name the pages use. What a page answers through its document is
/// the document's and is not listed. The page's text is its default
/// projection, the property with the empty name, first in the list
/// and in the record (the user's ruling of 2026-12-22 on the digests,
/// AT3); until 0.80 neither held it, and a listing of pages read no
/// page. The listing named the children: a page's was `section`.
#[test]
fn a_page_lists_its_own_stored_facts() {
    let a = site();
    assert_eq!(strs(&a, "/sites/*:props"), ["host, href, pages, links"]);
    assert_eq!(
        strs(&a, "//page[1]:props"),
        [", title, href, path, category, categories, description"]
    );
    assert_eq!(strs(&a, "//dir:props"), ["path, name"]);
    // What the level computes of a page is no property of it: the
    // three degrees, the rank and the count of dead links are
    // annotations, read at `:::` alone (the user's ruling of
    // 2026-12-23 on L116), so a page's record and its digests hold
    // the page's own data. They were the last five of the list above.
    // So is a page's depth in its site, `:::site-depth` (his ruling of
    // the same day on L120).
    assert_eq!(
        strs(
            &a,
            "//page[1] | %(i = :::in-degree; o = :::out-degree; m = :::mutual-degree; red = \
             :::redlinks; ranked = (:::pagerank > 0))"
        ),
        ["%(i = 2; o = 3; m = 2; red = 0; ranked = true)"]
    );
    assert_eq!(
        strs(
            &a,
            "//page[1] | %(r = ::pagerank; i = ::in-degree; u = ::in_degree)"
        ),
        ["%(r = null; i = null; u = null)"]
    );
    assert_eq!(strs(&a, "//page[1] | % | :path"), ["index.html"]);
    // a directory of the tree and a node inside a page's document
    assert_eq!(strs(&a, "/sites | :props | count"), ["0"]);
    assert_eq!(strs(&a, "//page[1]//paragraph[1] | :props | count"), ["1"]);
    // an alias answers and is not listed
    assert_eq!(
        strs(
            &a,
            "//page[1] | %(a = ::href; b = ::url; c = :::in-degree; d = :::in-degree)"
        ),
        [
            r#"%(a = "https://example.org/index.html"; b = "https://example.org/index.html"; c = 2; d = 2)"#
        ]
    );
}
