//! The SQLite store against the in-memory one, and the planner's
//! rungs against the scan: every query in the corpus must give
//! the same lines through all three routes.
#![cfg(feature = "sqlite")]

mod common;
use common::{files, page};
use quarb::{QueryResult, Value};
use quarb_web::db::sqlite::SqliteStore;
use quarb_web::db::{Dialect, SqlStore};
use quarb_web::plan::{Rung, plan};
use quarb_web::{MemoryStore, PageFile, SiteInput, WebAdapter, WebStore};

fn tmp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-web-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

fn lines<S: WebStore>(a: &WebAdapter<S>, q: &str) -> Vec<String> {
    match quarb::run(q, a).unwrap_or_else(|e| panic!("{q}: {e}")) {
        QueryResult::Values(v) => v.into_iter().map(|v| v.to_string()).collect(),
        QueryResult::Nodes(n) => n.into_iter().map(|n| a.locator(n)).collect(),
    }
}

/// The corpus: every shape the planner knows, and the ones it
/// must refuse.
const CORPUS: &[&str] = &[
    "//page @| count",
    "//page::path",
    "//page<tag:JSON>::title",
    "//page<category:Guides> @| count",
    "//page<orphan>::path",
    "//page[:::in-degree = 0]::title",
    "//page[:::in-degree > 1 && :::out-degree >= 1]::path",
    "//page[::title *= \"SQL\"]::path",
    "//page[::title == \"Quarb\"*]::path",
    "//page[::title == (/for (jq|SQL)/)]::path",
    "//page[::category = \"Start\" || ::category = \"Guides\"] @| count",
    "//page[!<-link]::path",
    "//page[(<-link @| count) > 1]::path",
    "//page[//paragraph[:: *= \"jq guide\"]]::path",
    "//page[//section[::lemma = \"Joins\"]]::title",
    "//page[//paragraph[:: == (/jq|SQL/)]] @| count",
    "//page[::title *= \"users\"]->link::title",
    "//page[::title *= \"users\"]<-link | link",
    "//page[:::in-degree > 0] @| top(2; :::pagerank) | %(::title; :::in-degree)",
    "//page @| top(3; :::site-depth) | %(::path)",
    "//page @| top(2; :::in-degree) | %(::path; :::in-degree)",
    "//page @| bottom(3; :::site-depth) | %(::path)",
    "//page<category:Guides> @| top(2; :::out-degree) | %(::path)",
    "//page @| top(0; :::site-depth) | %(::path)",
    "//page @| top(99; :::site-depth) @| count",
    "/sites/example.org/pages//page[::title *= \"SQL\"]::path",
    "/sites/*/pages//page[:::site-depth = 2] @| count",
    "/sites/example.org/pages/guides//page::path",
    "/sites/example.org/pages/guides//page @| count",
    "/sites/example.org/pages/guides//page[:::in-degree > 0] @| count",
    "/sites/example.org/pages/guides//page[//paragraph[:: *= \"jq\"]]::path",
    "//page[::title *= \"SQL\"]//section::lemma",
    "//page[::title *= \"SQL\"]//ref-->::title",
    "//page[\\\\<dir>::path = \"guides\"]::path",
    "//page[::title *= \"SQL\"]\\::path",
    "//page[::title *= \"SQL\"]\\/*::path",
    "//page[::title *= \"jq\"]->tag<-page::path",
    "//page[::description *= \"front\"] | link",
    "//page[::title != \"Home\"] @| count",
    "//page[:::pagerank > 0.2]::title",
    "//page[::title *= \"%\"] @| count",
    "//page[::title *= \"_\"] @| count",
    "//page[//paragraph[:: *= \"100% sure\"]]::path",
    "//page[//paragraph[:: *= \"under_score\"]]::path",
    "//page[//paragraph[:: *= \"it's\"]]::path",
    "//page[//paragraph[:: *= \"back\\\\slash\"]]::path",
    "//page[//paragraph[:: *= \"hidden style\"]] @| count",
    "//page[//paragraph[:: *= \"boundary crossing\"]] @| count",
    "//page[//paragraph[:: *= \"split word\"]]::path",
    "//page[//paragraph[:: *= \"non breaking\"]]::path",
    "//page[//paragraph[:: *= \"Notes\"]]::path",
];

fn adversarial() -> Vec<PageFile> {
    let mut f = files();
    f.push(PageFile {
        path: "edge.html".into(),
        html: page(
            "Edge cases",
            "<meta name=\"keywords\" content=\"edge\"><style>.x { content: 'hidden style' }</style>",
            "<p>100% sure about under_score and it's a back\\slash.</p><p>boundary</p><p>crossing lines.</p><p>A split <b>word</b> here and a non&nbsp;breaking space.</p>",
        ),
    });
    f
}

fn stores(name: &str) -> (WebAdapter<MemoryStore>, std::path::PathBuf) {
    let mem = WebAdapter::new(MemoryStore::build(
        SiteInput {
            base_url: "https://example.org/".into(),
            snapshot: None,
        },
        adversarial(),
    ));
    let path = tmp(&format!("{name}.db"));
    SqliteStore::create(&path, mem.store()).unwrap();
    (mem, path)
}

#[test]
fn the_sqlite_store_answers_like_the_memory_store() {
    let (mem, path) = stores("answers");
    let db = WebAdapter::new(SqliteStore::open(&path).unwrap());
    for q in CORPUS {
        assert_eq!(lines(&mem, q), lines(&db, q), "{q}");
    }
    // The catalog round-trips.
    let c = db.store().catalog();
    assert_eq!(c.sites[0].host, "example.org");
    assert_eq!(c.sites[0].page_count, 6);
}

#[test]
fn every_rung_agrees_with_the_scan() {
    let (mem, path) = stores("rungs");
    let mut full = 0;
    let mut prefilter = 0;
    let mut scan = 0;
    for q in CORPUS {
        let expected = lines(&mem, q);
        let p = plan(q, Dialect::Sqlite, false);
        let store = SqliteStore::open(&path).unwrap();
        match p.rung {
            Rung::Full => {
                full += 1;
                let n = store.count_where(&p.where_sql, &p.params);
                assert_eq!(
                    expected,
                    vec![n.to_string()],
                    "{q}: full rung ({})",
                    p.where_sql
                );
            }
            Rung::Prefilter => {
                prefilter += 1;
                let keys = match &p.limit {
                    Some(l) => {
                        store.keys_where_top(&p.where_sql, &p.params, &l.column, l.descending, l.n)
                    }
                    None => store.keys_where(&p.where_sql, &p.params),
                };
                let scoped = WebAdapter::new(store).with_scope(keys);
                assert_eq!(
                    expected,
                    lines(&scoped, q),
                    "{q}: prefilter rung ({})",
                    p.where_sql
                );
            }
            Rung::Scan => {
                scan += 1;
            }
        }
    }
    assert!(full >= 3, "{full} full");
    assert!(prefilter >= 20, "{prefilter} prefilter");
    assert!(scan >= 3, "{scan} scan");
}

#[test]
fn the_planner_names_its_rungs() {
    let cases: &[(&str, Rung, &str)] = &[
        ("//page @| count", Rung::Full, "count"),
        ("//page<tag:JSON> @| count", Rung::Full, "count"),
        ("//page[:::in-degree = 0] @| count", Rung::Full, "count"),
        ("//page[!<-link] @| count", Rung::Full, "count"),
        ("//page[::title *= \"x\"] @| count", Rung::Full, "count"),
        (
            "//page[::title == \"Q\"*] @| count",
            Rung::Prefilter,
            "verifies",
        ),
        (
            "//page[//paragraph[:: *= \"x\"]] @| count",
            Rung::Prefilter,
            "text-model",
        ),
        (
            "//page[::title *= \"x\"]::path",
            Rung::Prefilter,
            "candidates",
        ),
        (
            "/sites/example.org/pages/guides//page @| count",
            Rung::Scan,
            "subtree prefix",
        ),
        (
            "/sites/example.org/pages/guides//page[:::in-degree > 0] @| count",
            Rung::Scan,
            "subtree prefix",
        ),
        (
            "/sites/example.org/pages/guides//page[//paragraph[:: *= \"jq\"]]::path",
            Rung::Prefilter,
            "text-model",
        ),
        (
            "/sites/example.org/pages//page @| count",
            Rung::Full,
            "count",
        ),
        (
            "//page @| top(3; :::site-depth) | %(::path)",
            Rung::Prefilter,
            "top",
        ),
        (
            "//page[::title == \"Q\"*] @| top(3; :::site-depth) | %(::path)",
            Rung::Prefilter,
            "verifies",
        ),
        (
            "//page @| top(3; ::title) | %(::path)",
            Rung::Scan,
            "no predicate",
        ),
        ("//page::path", Rung::Scan, "no predicate"),
        (
            "//page[::title *= \"x\"]\\/*::path",
            Rung::Scan,
            "re-enters",
        ),
        (
            "//page[::title *= \"x\"] <=> //page",
            Rung::Scan,
            "correlation",
        ),
        ("//page[2]::path", Rung::Scan, "an ordinal predicate"),
        (
            "//page[(^//page @| count) > 5]::path",
            Rung::Scan,
            "re-enters",
        ),
        (
            "//page[^/sites/*::host = \"x\"]::path",
            Rung::Scan,
            "re-enters",
        ),
        (
            "//page[::lemma = \"x\"]::path",
            Rung::Scan,
            "cannot express",
        ),
        ("//tag::title", Rung::Scan, "no //page"),
        ("//page[::title *= \"x\"]<--::path", Rung::Scan, "re-enters"),
    ];
    for (q, rung, reason) in cases {
        let p = plan(q, Dialect::Sqlite, false);
        assert_eq!(&p.rung, rung, "{q}: {}", p.reason);
        assert!(p.reason.contains(reason), "{q}: {}", p.reason);
    }
    // Under a model the planner stands down.
    assert_eq!(
        plan("//page @| count", Dialect::Sqlite, true).rung,
        Rung::Scan
    );
    // Postgres renders numbered parameters and LIKE.
    let p = plan(
        "//page[::title *= \"x\" && :::in-degree > 2]::path",
        Dialect::Postgres,
        false,
    );
    assert!(
        p.where_sql.contains("$1") && p.where_sql.contains("$2"),
        "{}",
        p.where_sql
    );
    assert!(p.where_sql.contains("LIKE"), "{}", p.where_sql);
}

#[test]
fn regex_factors_are_required_substrings() {
    use quarb_web::plan::regex_factors;
    assert_eq!(
        regex_factors("mitragliatric[ei] Lewis"),
        ["mitragliatric", " Lewis"]
    );
    assert_eq!(regex_factors("(?i)mitra"), Vec::<String>::new());
    assert_eq!(regex_factors("jq|SQL"), Vec::<String>::new());
    assert_eq!(
        regex_factors("^Quarb for (jq|SQL) users$"),
        ["Quarb for ", " users"]
    );
    assert_eq!(regex_factors("ab+cd"), ["cd"]);
}

#[test]
fn the_scope_leaves_crosslinks_and_grafts_alone() {
    let (mem, path) = stores("scope");
    let store = SqliteStore::open(&path).unwrap();
    // Scope to one page: its links reach outside the scope, its
    // graft is intact, and enumeration is narrowed.
    let keys = store.keys_where("p.kind = 'page' AND p.path = 'guides/jq.html'", &[]);
    let scoped = WebAdapter::new(store).with_scope(keys);
    assert_eq!(lines(&scoped, "//page::path"), ["guides/jq.html"]);
    assert_eq!(
        lines(&scoped, "//page->link::path"),
        lines(&mem, "/sites/example.org/pages/guides/jq->link::path")
    );
    assert_eq!(
        lines(&scoped, "//page<-link::path"),
        lines(&mem, "/sites/example.org/pages/guides/jq<-link::path")
    );
    assert_eq!(
        lines(&scoped, "//page//section::lemma"),
        lines(&mem, "/sites/example.org/pages/guides/jq//section::lemma")
    );
    assert_eq!(lines(&scoped, "//dir::path"), ["guides"]);
    assert_eq!(
        lines(&scoped, "//tag @| count"),
        lines(&mem, "//tag @| count")
    );
    let _ = Value::Null;
}

#[test]
fn the_index_backed_store_carries_roles_and_resources() {
    // the memory store's edges by role, its resources and its
    // fragment landings cross into the SQLite store and answer the
    // same (spec: Quarb Readings, the web reading)
    let mut fs = files();
    fs.push(PageFile {
        path: "spec.html".into(),
        html: page(
            "The spec",
            "<link rel=\"alternate\" type=\"application/pdf\" href=\"spec/quarb.pdf\"><link rel=\"alternate\" hreflang=\"ru\" href=\"https://example.ru/spec.html\"><link rel=\"stylesheet\" href=\"style.css\">",
            "<header><nav><a href=\"index.html\">Home</a></nav></header><main><p>See the <a href=\"guides/sql.html#joins\">joins</a> and a <a href=\"https://spam.example/\" rel=\"nofollow\">user link</a>.</p></main><footer><a href=\"about.html\">About</a></footer>",
        ),
    });
    let mem = WebAdapter::new(MemoryStore::build(
        SiteInput {
            base_url: "https://example.org/".into(),
            snapshot: None,
        },
        fs,
    ));
    let path = tmp("roles.db");
    let db = WebAdapter::new(SqliteStore::create(&path, mem.store()).unwrap());
    let spec = "/sites/example.org/pages/spec.html";
    for q in [
        "//page @| count",
        "//resource::url",
        "//resource<pdf> @| count",
        "//resource<external>::url",
        &format!("{spec}->pdf::path"),
        &format!("{spec}->altlang[$-::hreflang = \"ru\"]::url"),
        &format!("{spec}->asset[$-::rel = \"stylesheet\"]::path"),
        &format!("{spec}->navbar::path"),
        &format!("{spec}->footer::path"),
        &format!("{spec}->link[$-::nofollow]::url"),
        &format!("{spec}->link"),
        "/sites/example.org/pages/about.html<-navbar::path",
        "/sites/example.org/pages/about.html<-footer::path",
        "/sites/example.org/pages/index.html<-navbar::path",
        "//page[->pdf]::title",
        "/sites/example.org/pages/spec.html:::out-degree",
        "/sites/example.org/pages/guides/sql.html:::in-degree",
    ] {
        assert_eq!(lines(&db, q), lines(&mem, q), "{q}");
    }
    // the fragment lands on the Joins section in both
    let land = lines(&db, &format!("{spec}->link"));
    assert!(
        land.iter()
            .any(|l| l.starts_with("/sites/example.org/pages/guides/sql.html!")),
        "{land:?}"
    );
    assert_eq!(lines(&db, "//resource<pdf> @| count"), ["1"]);
    assert_eq!(lines(&db, "//page[->pdf]::title"), ["The spec"]);
}

/// Four pages whose links meet every case of the page graph: A
/// links to its own section, to its own fragment that no node bears,
/// into two sections of B, to C twice, to another host and to a page
/// that is not there; B links back to A; D links into A's section
/// and to A by the name no node bears. Both stores.
fn linked(name: &str) -> (WebAdapter<MemoryStore>, WebAdapter<SqliteStore>) {
    let fs = vec![
        PageFile {
            path: "a.html".into(),
            html: page(
                "A",
                "",
                "<h2 id=\"own\">Own</h2><p><a href=\"#own\">this section</a>, <a href=\"#nowhere\">a name no node bears</a>, <a href=\"b.html#part\">a part of B</a>, <a href=\"b.html#part-two\">another part of B</a>, <a href=\"c.html\">C</a>, <a href=\"c.html\">C again</a>, <a href=\"https://other.example/x\">elsewhere</a> and <a href=\"/gone.html\">a page that is not there</a>.</p>",
            ),
        },
        PageFile {
            path: "b.html".into(),
            html: page(
                "B",
                "",
                "<h2 id=\"part\">Part</h2><p>One.</p><h2 id=\"part-two\">Part two</h2><p>Back to <a href=\"a.html\">A</a>.</p>",
            ),
        },
        PageFile {
            path: "c.html".into(),
            html: page("C", "", "<p>Nothing leaves here.</p>"),
        },
        PageFile {
            path: "d.html".into(),
            html: page(
                "D",
                "",
                "<p><a href=\"a.html#own\">A's own section</a> and <a href=\"a.html#nowhere\">A by a name no node bears</a>.</p>",
            ),
        },
    ];
    let mem = WebAdapter::new(MemoryStore::build(
        SiteInput {
            base_url: "https://example.org/".into(),
            snapshot: None,
        },
        fs,
    ));
    let path = tmp(&format!("{name}.db"));
    let db = WebAdapter::new(SqliteStore::create(&path, mem.store()).unwrap());
    (mem, db)
}

/// A link to the page's own fragment lands on the node bearing the
/// name, and where no node bears it, nowhere: a page is no link of
/// its own. (It landed on the page, which then listed itself under
/// `->link`, where `<-link` never lists a page under itself: on a
/// site of 91 pages seven did, by an id their text keeps on no
/// node.) From another page the same fragment lands on the page, as
/// the Readings say of a name no node bears.
#[test]
fn a_link_to_the_pages_own_fragment_that_no_node_bears_is_no_edge() {
    let (mem, db) = linked("own-fragment");
    let at = |p: &str| format!("/sites/example.org/pages/{p}");
    let checks: Vec<(String, Vec<&str>)> = vec![
        // A's own section, B's two sections, C and the resource;
        // never A
        (format!("{}->link @| count", at("a.html")), vec!["5"]),
        (
            format!("{}->link | :kind @| sort", at("a.html")),
            vec!["page", "resource", "section", "section", "section"],
        ),
        (
            format!("{}->link<page>::path", at("a.html")),
            vec!["c.html"],
        ),
        (
            format!("{}<-link::path", at("a.html")),
            vec!["b.html", "d.html"],
        ),
        (
            format!("{}->link | :kind @| sort", at("d.html")),
            vec!["page", "section"],
        ),
        (
            format!("{}->link<page>::path", at("d.html")),
            vec!["a.html"],
        ),
    ];
    for (q, want) in &checks {
        assert_eq!(&lines(&mem, q), want, "memory: {q}");
        assert_eq!(&lines(&db, q), want, "sqlite: {q}");
    }
}

/// The degree columns are the page graph's, in both stores (the
/// user's ruling of 2026-11-26 on the articles' review A14; spec:
/// Quarb Readings, the web reading): the number of other pages a
/// page links to and is linked from, a link into a section counted
/// to the page that holds it, a link written twice once, and a
/// resource, a redlink and the page itself not at all. The link axis
/// reaches a link's exact target and its count is no degree; the
/// queries below fold it to the page graph and so reproduce the
/// columns. (On a site of 91 pages twelve escaped
/// `->link<page> @| count`: five linked only into another page's
/// sections, and seven listed themselves.) Two cautions on the
/// folding query, neither met here: `\\page` is every page above a
/// node, so where a page stands under a page it wants the nearest;
/// and a category with a document of its own is a node of the graph
/// that is no `page`.
#[test]
fn the_degree_columns_are_the_page_graphs() {
    let (mem, db) = linked("degrees");
    let at = |p: &str| format!("/sites/example.org/pages/{p}");
    let columns = "%(i = :::in-degree; o = :::out-degree; m = :::mutual-degree; r = :::redlinks)";
    // the page a link lands in: the node itself where it is a page,
    // else the page above it
    let reached = r#"->link<!resource> | (:kind = "page" ? :id : (\\page:id)) @| unique"#;
    let checks: Vec<(String, Vec<&str>)> = vec![
        // A links to B (twice, into two sections) and to C (twice):
        // two pages; itself, the resource and the redlink are none
        (
            format!("{} | {columns}", at("a.html")),
            vec!["%(i = 2; o = 2; m = 1; r = 1)"],
        ),
        (
            format!("{} | {columns}", at("b.html")),
            vec!["%(i = 1; o = 1; m = 1; r = 0)"],
        ),
        (
            format!("{} | {columns}", at("c.html")),
            vec!["%(i = 1; o = 0; m = 0; r = 0)"],
        ),
        (
            format!("{} | {columns}", at("d.html")),
            vec!["%(i = 0; o = 1; m = 0; r = 0)"],
        ),
        // the columns against the axis folded to the page graph: no
        // page differs
        (
            format!(
                "//page | .me(:id) | [:::out-degree != ({reached} @| [$_ != $.me] @| count)] @| count"
            ),
            vec!["0"],
        ),
        (
            "//page[:::in-degree != (<-link @| count)] @| count".to_string(),
            vec!["0"],
        ),
        (
            format!(
                "//page | .o({reached} @| @) | [:::mutual-degree != (<-link[:id <<= $.o] @| count)] @| count"
            ),
            vec!["0"],
        ),
    ];
    for (q, want) in &checks {
        assert_eq!(&lines(&mem, q), want, "memory: {q}");
        assert_eq!(&lines(&db, q), want, "sqlite: {q}");
    }
}

/// The index records the length of each page's source and answers it
/// as `:::size`, as the store it was written from does. An index
/// built before 0.77 has no such table, and its pages answer null.
#[test]
fn the_index_records_a_pages_size() {
    let mut sizes = std::collections::HashMap::new();
    sizes.insert("guides/jq.html".to_string(), 4096u64);
    let mem = WebAdapter::new(MemoryStore::build_sized(
        SiteInput {
            base_url: "https://example.org/".into(),
            snapshot: None,
        },
        files(),
        &sizes,
    ));
    let path = tmp("sizes.db");
    let _ = std::fs::remove_file(&path);
    SqliteStore::create(&path, mem.store()).unwrap();
    let db = WebAdapter::new(SqliteStore::open(&path).unwrap());
    assert_eq!(
        lines(&db, r#"//page[::path = "guides/jq.html"] | :::size"#),
        ["4096_B"]
    );
    for q in [
        "//page | %(::path; :::size)",
        "//page[:::size > 1_KiB]::path",
        "//page | :::size @| sum",
        "//dir | :::size",
    ] {
        assert_eq!(lines(&db, q), lines(&mem, q), "{q}");
    }
    drop(db);
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute("DROP TABLE page_size", []).unwrap();
    drop(conn);
    let before = WebAdapter::new(SqliteStore::open(&path).unwrap());
    assert_eq!(
        lines(
            &before,
            r#"//page[::path = "guides/jq.html"] | :::size | type"#
        ),
        ["null"]
    );
    assert_eq!(
        lines(&before, "//page @| count"),
        lines(&mem, "//page @| count")
    );
}
