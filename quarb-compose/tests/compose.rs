//! Composition over a filesystem fixture.
use quarb_compose::ComposeAdapter;
use quarb_fs::{FsAdapter, FsOptions};

fn fixture(name: &str) -> std::path::PathBuf {
    // A unique dir per test: the two tests run in parallel, so a shared
    // dir would let one's `remove_dir_all` wipe the other mid-read.
    let dir = std::env::temp_dir().join(format!("quarb-compose-test-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("store.json"),
        r#"{"books": [{"t": "Dracula", "p": 9}, {"t": "Anna Karenina", "p": 7}]}"#,
    )
    .unwrap();
    std::fs::write(dir.join("names.csv"), "name,qty\nAda,2\nBo,1\n").unwrap();
    std::fs::write(dir.join("plain.txt"), "not a tree").unwrap();
    dir
}

fn values(a: &impl quarb::ArborAdapter, q: &str) -> Vec<String> {
    match quarb::run(q, a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|n| format!("{:?}", n)).collect(),
    }
}

#[test]
fn grafts_parse_lazily_and_compose() {
    let dir = fixture("lazy");
    let a = ComposeAdapter::new(FsAdapter::with_options(&dir, FsOptions::default()).unwrap());
    // Through the boundary: fs path, then json path.
    assert_eq!(
        values(&a, "/store.json/books/*[/p:: < 8]/t::"),
        ["Anna Karenina"]
    );
    // CSV grafts too.
    assert_eq!(values(&a, "/names.csv/*[::qty > 1]::name"), ["Ada"]);
    // A plain text file grafts at the text level: blank-line
    // paragraphs under the leaf.
    assert_eq!(values(&a, "/plain.txt/* @| count"), ["1"]);
    assert_eq!(values(&a, "/plain.txt/paragraph::"), ["not a tree"]);
    assert_eq!(values(&a, "/plain.txt::"), ["not a tree"]);
    // Inner parents climb back out to the outer tree.
    assert_eq!(
        values(&a, "/store.json/books\\\\store.json/books/*/t:: @| count"),
        ["2"]
    );
}

/// An archive leaf grafts by path — and the archive composes in
/// turn, so one path runs filesystem → tar.gz → JSON.
#[test]
fn archive_leaves_graft_by_path() {
    let dir = fixture("archive");
    let tarball = {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let mut ar = tar::Builder::new(gz);
        let json =
            br#"{"services": [{"name": "web", "port": 8080}, {"name": "db", "port": 5432}]}"#;
        let mut h = tar::Header::new_gnu();
        h.set_size(json.len() as u64);
        h.set_mode(0o644);
        h.set_cksum();
        ar.append_data(&mut h, "app/config/services.json", &json[..])
            .unwrap();
        ar.into_inner().unwrap().finish().unwrap()
    };
    std::fs::write(dir.join("app.tar.gz"), tarball).unwrap();

    let with_paths = ComposeAdapter::with_source_paths(
        FsAdapter::with_options(&dir, FsOptions::default()).unwrap(),
        |fs, n| Some(fs.path(n)),
    );
    assert_eq!(
        values(
            &with_paths,
            "//*.tar.gz//services.json/services/*[/port:: > 6000]/name::"
        ),
        ["web"]
    );
    // Without the path hook, the binary leaf stays a leaf.
    let without = ComposeAdapter::new(FsAdapter::with_options(&dir, FsOptions::default()).unwrap());
    assert_eq!(values(&without, "/app.tar.gz/* @| count"), ["0"]);
}

/// Regression: grafted node ids must stay inside the low 56 bits so
/// they survive being packed into a `MountAdapter`, which reserves the
/// high byte (bits 56–63) for the mount index. A graft tag at bit 63
/// spilled into that byte — corrupting the mount index and panicking
/// when a mount wrapped an archive/bucket `ComposeAdapter`. The tag now
/// lives at bit 55, inside the inner window.
#[test]
fn grafted_ids_fit_the_mount_inner_window() {
    let dir = fixture("mount-window");
    let a = ComposeAdapter::new(FsAdapter::with_options(&dir, FsOptions::default()).unwrap());
    match quarb::run("/store.json/books/*", &a).unwrap() {
        quarb::QueryResult::Nodes(ns) => {
            assert!(!ns.is_empty(), "expected grafted book nodes");
            for n in ns {
                assert_eq!(
                    n.0 >> 56,
                    0,
                    "grafted id {:#x} escapes the 56-bit mount inner window",
                    n.0
                );
            }
        }
        quarb::QueryResult::Values(_) => panic!("expected nodes"),
    }
}

/// A grafted node's data provenance falls through to the outer leaf
/// it was parsed from: the file's path and mtime, exactly as the
/// file itself answers them.
#[test]
fn grafted_nodes_inherit_outer_leaf_provenance() {
    let dir = fixture("prov");
    let a = ComposeAdapter::new(FsAdapter::with_options(&dir, FsOptions::default()).unwrap());
    // Inside the graft and on the file: same source, same instant.
    assert_eq!(
        values(&a, "/store.json/books/*[/t:: = 'Dracula']:source"),
        values(&a, "/store.json:source")
    );
    assert_eq!(
        values(&a, "/store.json/books/*[/t:: = 'Dracula']:instant"),
        values(&a, "/store.json:instant")
    );
    // No layer names a source here (the directory is the apex): the file
    // is a part of the path, and `!` stands where the path enters the
    // grafted document (the user's ruling of 2026-12-05, D19 and D20;
    // until 0.78 the file's path on the machine was the source and the
    // path began inside the file).
    assert_eq!(values(&a, "/store.json/books:source"), [""]);
    assert_eq!(values(&a, "/store.json:path"), ["/store.json"]);
    assert_eq!(values(&a, "/store.json/books:path"), ["/store.json!/books"]);
}

/// `::key` dual exposure answers *at* the graft root, not only one
/// level in: the outer leaf holding the JSON text is also the
/// grafted document's root.
#[test]
fn dual_exposure_at_graft_root() {
    let dir = std::env::temp_dir().join("quarb-compose-dualroot-test");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("meta.json"),
        r#"{"device":"phone","geo":{"city":"London"}}"#,
    )
    .unwrap();
    let fs = quarb_fs::FsAdapter::new(&dir).unwrap();
    let a = quarb_compose::ComposeAdapter::new(fs);
    // The file node IS the graft root: the fs adapter has no
    // ::device for it, so the property falls through to the
    // grafted document's root.
    let got = match quarb::run("/'meta.json'::device", &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        _ => panic!("expected values"),
    };
    assert_eq!(got, ["phone"]);
    // and the names of those properties are among the file's
    let names = match quarb::run("/'meta.json' | :props | ...", &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        _ => panic!("expected values"),
    };
    // (`geo` is an object, a child node reached by the step, and no
    // property: the user's ruling of 2026-12-22, L103. It was listed.)
    // (the file's own text is its default projection, which is the
    // property with the empty name and stands first: the user's
    // ruling of 2026-12-22 on the digests, AT3)
    assert_eq!(names, ["", "device"]);
}

/// Source leaves graft at the level the mount chose: the syntax
/// level by default (`//function_item` answers), the code level
/// with `SourceGraft::Code` (declared identifiers are the
/// names — the filesystem path continues into the program).
#[test]
fn source_graft_level_is_per_mount() {
    use quarb_compose::SourceGraft;
    let dir = fixture("source-graft");
    std::fs::write(
        dir.join("lexer.rs"),
        "/// Scan.\npub fn lex(input: &str) -> usize {\n    fn is_name_char(c: char) -> bool {\n        c.is_alphanumeric()\n    }\n    input.chars().filter(|c| is_name_char(*c)).count()\n}\n",
    )
    .unwrap();
    std::fs::write(dir.join("util.py"), "def helper(a, b):\n    return a + b\n").unwrap();
    std::fs::write(
        dir.join("main.c"),
        "static int helper(int a, int b) { return a + b; }\n",
    )
    .unwrap();

    // Default: the syntax level, exactly as before.
    let a = ComposeAdapter::new(FsAdapter::with_options(&dir, FsOptions::default()).unwrap());
    assert_eq!(
        values(&a, "/lexer.rs//function_item::name"),
        ["lex", "is_name_char"]
    );
    assert_eq!(values(&a, "//lex @| count"), ["0"]);

    // Opted up: the code level, one namespace — dirs, files,
    // declarations.
    let a = ComposeAdapter::new(FsAdapter::with_options(&dir, FsOptions::default()).unwrap())
        .with_source_graft(SourceGraft::Code);
    assert_eq!(values(&a, "/lexer.rs/lex/is_name_char @| count"), ["1"]);
    // lex, is_name_char, the filter closure (a lambda IS a
    // <function>), and the two helpers.
    assert_eq!(values(&a, "//*<function>:name @| count"), ["5"]);
    assert_eq!(values(&a, "//helper:name @| count"), ["2"]);
    assert_eq!(values(&a, "//function_item @| count"), ["0"]);
    // The locator shows the seam with the bang, the query never
    // sees it.
    let node = match quarb::run("//is_name_char", &a).unwrap() {
        quarb::QueryResult::Nodes(ns) => ns[0],
        _ => panic!("expected nodes"),
    };
    let fs_locator = |n| a.outer().path(n).display().to_string();
    assert!(
        a.locator(node, fs_locator)
            .ends_with("lexer.rs!/lex/is_name_char")
    );
}

/// A site as a tarball of pages, read at the text level: every
/// page grafts as sections and paragraphs, and the file that
/// holds a page wears what the page's head declares — its tags
/// as traits, its category, its Open Graph facts.
#[test]
fn a_tarball_of_pages_at_the_text_level() {
    use quarb_archive::ArchiveAdapter;
    use quarb_compose::DocumentGraft;
    let page = |name: &str, title: &str, section: &str, tags: &str, body: &str| {
        format!(
            r##"<!doctype html><html lang="en"><head><title>{title}</title>
<meta name="keywords" content="{tags}">
<meta property="article:section" content="{section}">
<meta property="og:type" content="article">
<link rel="canonical" href="https://quarb.org/{name}">
</head><body><nav>chrome</nav><main><h1>{title}</h1>{body}</main><footer>foot</footer></body></html>"##
        )
    };
    let files = [
        (
            "capsa.html",
            page(
                "capsa.html",
                "Capsa",
                "Data Model",
                "capsa, register",
                "<h2>The register</h2><p>The register holds push-only scalars.</p>",
            ),
        ),
        (
            "guides/jq.html",
            page(
                "guides/jq.html",
                "Quarb for jq Users",
                "Guides",
                "guide, jq",
                "<h2>Filters</h2><p>select becomes a predicate.</p>",
            ),
        ),
        (
            "guides/sql.html",
            page(
                "guides/sql.html",
                "Quarb for SQL Users",
                "Guides",
                "guide, sql",
                "<h2 id=\"joins\">Joins</h2><p>The register keeps the witness.</p>",
            ),
        ),
    ];
    let bytes = {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let mut ar = tar::Builder::new(gz);
        for (name, html) in &files {
            let mut h = tar::Header::new_gnu();
            h.set_size(html.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            ar.append_data(&mut h, name, html.as_bytes()).unwrap();
        }
        ar.into_inner().unwrap().finish().unwrap()
    };
    let site = ComposeAdapter::new(ArchiveAdapter::from_tar_bytes(&bytes).unwrap())
        .with_document_graft(DocumentGraft::Text);
    // The text level, not the DOM: sections and paragraphs, chrome gone.
    assert_eq!(
        values(&site, "/guides/jq.html//section::lemma"),
        vec!["Quarb for jq Users", "Filters"]
    );
    assert_eq!(
        values(&site, "//paragraph[:: *= \"register\"] | \\::lemma"),
        vec!["The register", "Joins"]
    );
    // A page's declared tags are the traits of the file that holds it.
    assert_eq!(
        values(&site, "//*<tag:guide>::title"),
        vec!["Quarb for jq Users", "Quarb for SQL Users"]
    );
    assert_eq!(
        values(&site, "//*<tag:capsa>::category"),
        vec!["Data Model"]
    );
    assert_eq!(
        values(&site, "//*[::category = \"Guides\"]::tags"),
        vec!["guide, jq", "guide, sql"]
    );
    // ...and every declaration, verbatim, under the name it was made
    // with: a field of the page's `::head`.
    assert_eq!(
        values(&site, "/capsa.html::head:\"og:type\""),
        vec!["article"]
    );
    // A hit links back to its page, narrowed to its section.
    assert_eq!(
        values(&site, "//paragraph[:: *= \"witness\"] | link | :href"),
        vec![
            "https://quarb.org/guides/sql.html#joins:~:text=The%20register%20keeps%20the%20witness%2E"
        ]
    );
    // The DOM level is still the default.
    let dom = ComposeAdapter::new(ArchiveAdapter::from_tar_bytes(&bytes).unwrap());
    assert_eq!(values(&dom, "/capsa.html//h2::"), vec!["The register"]);
}

/// The data level is per-mount (`?graft=json2`, the ruling of
/// 2026-11-17): JSON, YAML and TOML leaves graft with their scalars
/// as child nodes by default, as properties where the mount asks,
/// reading by reading.
#[test]
fn data_graft_level_is_per_mount() {
    use quarb_compose::DataGraft;
    let dir = fixture("data-graft");
    std::fs::write(
        dir.join("order.json"),
        r#"{"total": 31, "ship": {"city": "Lyon"}}"#,
    )
    .unwrap();
    std::fs::write(dir.join("order.yaml"), "total: 31\nship:\n  city: Lyon\n").unwrap();
    std::fs::write(
        dir.join("order.toml"),
        "total = 31\n[ship]\ncity = \"Lyon\"\n",
    )
    .unwrap();
    let open = || FsAdapter::with_options(&dir, FsOptions::default()).unwrap();

    // Default: a scalar is a child node.
    let a = ComposeAdapter::new(open());
    assert_eq!(values(&a, "/order.json/* @| count"), ["2"]);
    assert_eq!(values(&a, "/order.json/ship/city::"), ["Lyon"]);

    // json2: the JSON leaf lists its structural children alone and
    // answers its scalars as properties; the YAML leaf as before.
    let a = ComposeAdapter::new(open()).with_data_graft(DataGraft::parse("json2").unwrap());
    assert_eq!(values(&a, "/order.json/* @| count"), ["1"]);
    assert_eq!(values(&a, "/order.json::total"), ["31"]);
    assert_eq!(values(&a, "/order.json/ship::city"), ["Lyon"]);
    assert_eq!(values(&a, "/order.yaml/* @| count"), ["2"]);

    // a list names several
    let a = ComposeAdapter::new(open())
        .with_data_graft(DataGraft::parse("json2, yaml2,toml2").unwrap());
    assert_eq!(values(&a, "/order.yaml/* @| count"), ["1"]);
    assert_eq!(values(&a, "/order.yaml/ship::city"), ["Lyon"]);
    assert_eq!(values(&a, "/order.toml/* @| count"), ["1"]);
    assert_eq!(values(&a, "/order.toml::total"), ["31"]);

    // a word that names no property reading is refused by name
    let e = DataGraft::parse("json2,xml2").unwrap_err();
    assert!(
        e.contains(r#""xml2" names no reading a graft takes (one of json2, yaml2, toml2)"#),
        "{e}"
    );
}

/// The command takes the property readings by the option's words:
/// `graft(json2)` is JSON with its scalars as properties (JSON
/// lines where the text is no one document), `yaml2` and `toml2`
/// alike. The mount's own choice does not reach the command, and a
/// word that names nothing is refused with spellings that answer.
#[test]
fn graft_command_takes_the_property_readings() {
    use quarb::ArborAdapter;
    use quarb_compose::DataGraft;
    let dir = fixture("data-graft-command");
    let a = ComposeAdapter::new(FsAdapter::with_options(&dir, FsOptions::default()).unwrap());
    let json = r#"{"total": 31, "ship": {"city": "Lyon"}}"#;

    let node = a.graft_text(json, Some("json")).unwrap();
    assert_eq!(a.children(node).len(), 2);
    let node = a.graft_text(json, Some("json2")).unwrap();
    assert_eq!(a.children(node).len(), 1);
    assert_eq!(
        a.property(node, "total").map(|v| v.to_string()),
        Some("31".to_string())
    );
    assert!(
        a.locator(node, |_| String::new())
            .starts_with("graft(json2)!"),
        "{}",
        a.locator(node, |_| String::new())
    );
    // JSON lines under the same word, as the `json2:` mount reads
    let node = a
        .graft_text("{\"total\": 31}\n{\"total\": 7}\n", Some("json2"))
        .unwrap();
    assert_eq!(a.children(node).len(), 2);
    let node = a
        .graft_text("total: 31\nship:\n  city: Lyon\n", Some("yaml2"))
        .unwrap();
    assert_eq!(a.children(node).len(), 1);
    let node = a
        .graft_text("total = 31\n[ship]\ncity = \"Lyon\"\n", Some("toml2"))
        .unwrap();
    assert_eq!(a.children(node).len(), 1);

    // the mount's choice is for its own leaves: the command's bare
    // `json` stays the node reading under it
    let b = ComposeAdapter::new(FsAdapter::with_options(&dir, FsOptions::default()).unwrap())
        .with_data_graft(DataGraft::parse("json2").unwrap());
    let node = b.graft_text(json, Some("json")).unwrap();
    assert_eq!(b.children(node).len(), 2);

    // a text that is not written in the notation is told apart from
    // a refusal (the command answers null there and tells it), under
    // the word the operand wrote; a word that names nothing is the
    // refusal, with spellings that answer (the hint once offered
    // `graft(text:json3)`, itself refused)
    let e = a.graft_text("not json", Some("json2")).unwrap_err();
    assert_eq!(
        e,
        quarb::GraftRefusal::NotWritten {
            notation: "json2".to_string(),
            text: "not json".to_string()
        }
    );
    let e = a.graft_text("<a><b></a>", Some("xml")).unwrap_err();
    assert_eq!(
        e,
        quarb::GraftRefusal::NotWritten {
            notation: "xml".to_string(),
            text: "<a><b></a>".to_string()
        }
    );
    let quarb::GraftRefusal::Refused(e) = a.graft_text(json, Some("json3")).unwrap_err() else {
        panic!("a word that names no notation is refused");
    };
    assert!(
        e.starts_with("graft(json3): 'json3' names no notation; one of json, "),
        "{e}"
    );
    assert!(
        e.ends_with(
            "or a source language's word (rs or rust, py or python, js or javascript, mjs, cjs, \
             jsx, c, h); a property reading, json2, yaml2, toml2; or a reading over a notation, \
             graft(text:markdown)"
        ),
        "{e}"
    );
}

/// A table of a thousand rows that counts how often its listing is
/// asked: root 0, the table `t` 1, the rows 2..=1001 (named by their
/// number from one), and a childless leaf `empty` 1002. It prices a
/// child step from its catalog and reads a prefix by key, as a
/// relational source does.
struct CountedTable {
    listed: std::cell::Cell<usize>,
}

impl quarb::ArborAdapter for CountedTable {
    fn root(&self) -> quarb::NodeId {
        quarb::NodeId(0)
    }
    fn children(&self, node: quarb::NodeId) -> Vec<quarb::NodeId> {
        match node.0 {
            0 => vec![quarb::NodeId(1), quarb::NodeId(1002)],
            1 => {
                self.listed.set(self.listed.get() + 1);
                (2..=1001).map(quarb::NodeId).collect()
            }
            _ => Vec::new(),
        }
    }
    fn name(&self, node: quarb::NodeId) -> Option<String> {
        match node.0 {
            0 => None,
            1 => Some("t".to_string()),
            1002 => Some("empty".to_string()),
            n => Some((n - 1).to_string()),
        }
    }
    fn parent(&self, node: quarb::NodeId) -> Option<quarb::NodeId> {
        match node.0 {
            0 => None,
            1 | 1002 => Some(quarb::NodeId(0)),
            _ => Some(quarb::NodeId(1)),
        }
    }
    fn children_named(&self, node: quarb::NodeId, name: &str) -> Vec<quarb::NodeId> {
        match (node.0, name) {
            (0, "t") => vec![quarb::NodeId(1)],
            (0, "empty") => vec![quarb::NodeId(1002)],
            (1, row) => row
                .parse::<u64>()
                .ok()
                .filter(|n| (1..=1000).contains(n))
                .map(|n| vec![quarb::NodeId(n + 1)])
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }
    fn select(&self, from: quarb::NodeId, plan: &quarb::StepPlan<'_>) -> Option<quarb::Selection> {
        // the prefix of the table's rows, read by key
        if from.0 == 1
            && plan.axis == quarb::PlanAxis::Child
            && plan.name.is_none()
            && plan.conjuncts.is_empty()
        {
            let k = plan.limit? as u64;
            return Some(quarb::Selection {
                nodes: (2..2 + k.min(1000))
                    .map(|n| (quarb::NodeId(n), 1))
                    .collect(),
                applied: Vec::new(),
            });
        }
        quarb::adapter::select_by_hooks(self, from, plan)
    }
    fn estimate(&self, scope: &[&str], _plan: &quarb::StepPlan<'_>) -> Option<quarb::Estimate> {
        let nodes = match scope {
            ["t"] => (1000, 1000),
            _ => (0, 2),
        };
        Some(quarb::Estimate {
            nodes,
            bytes: None,
            requests: None,
            latency: quarb::Latency::Local,
            confidence: quarb::Confidence::Exact,
        })
    }
}

#[test]
fn a_plan_does_not_list_a_table_to_learn_it_has_rows() {
    // The composed view prices a child step from a scope by the
    // outer adapter's estimate, unless the scope names a childless
    // leaf, which a child step would read into as a graft (the bound
    // above is then open). To learn that a table is no such leaf its
    // whole listing was asked: a plan over a database read the table
    // it was pricing. It asks for one child, which the source reads
    // by key.
    let composed = ComposeAdapter::new(CountedTable {
        listed: std::cell::Cell::new(0),
    });
    let child = |name: Option<&'static str>| quarb::StepPlan {
        axis: quarb::PlanAxis::Child,
        name,
        conjuncts: Vec::new(),
        traits: Vec::new(),
        limit: None,
        cap: quarb::Cap::NONE,
        order: None,
    };
    use quarb::ArborAdapter;
    // a row by its name and every row: the table's own estimate
    // stands, and the listing was not asked
    for plan in [child(Some("7")), child(None)] {
        let e = composed.estimate(&["t"], &plan).unwrap();
        assert_eq!(e.nodes, (1000, 1000));
        assert_eq!(e.confidence, quarb::Confidence::Exact);
    }
    assert_eq!(composed.outer().listed.get(), 0, "the table was listed");
    // a childless leaf is still found so, by its (empty) listing:
    // the adapter says nothing of it under a limit, and a child step
    // from it may read into a graft, so the bound above is open
    let e = composed.estimate(&["empty"], &child(None)).unwrap();
    assert_eq!(e.nodes.1, u64::MAX);
    assert_eq!(e.confidence, quarb::Confidence::Bound);
}

/// A run's answer and what it was told beside it, as a host tells
/// it: what waits from the reads outside a run, then the run's own.
#[cfg(unix)]
fn told(query: &str, adapter: &impl quarb::ArborAdapter) -> (Vec<String>, Vec<String>) {
    let (result, diagnostics) =
        quarb::run_told_with_defs(query, &quarb::Defs::default(), adapter).unwrap();
    let values = match result {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|n| format!("{:?}", n)).collect(),
    };
    let lines = quarb::take_at_mount()
        .iter()
        .chain(diagnostics.iter())
        .map(|d| d.line())
        .collect();
    (values, lines)
}

/// A file that cannot be read, under the layer that opens files (the
/// user's ruling of 2026-12-21, lang's L28). A path into it is told
/// of as it was, in the words of a file that could not be opened
/// under its notation. Its value is null and is told of by the
/// directory's adapter, in the words of a null. A run that does both
/// is told once, of the read that came first: the two lines begin
/// with the file's name, and the second is dropped.
#[test]
#[cfg(unix)]
fn a_file_that_cannot_be_read_is_told_of_once() {
    use std::os::unix::fs::PermissionsExt;
    let dir = fixture("locked");
    let locked = dir.join("notes.json");
    std::fs::write(&locked, r#"{"keeper": "Aristarchus"}"#).unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    // (a run as root reads it all the same: nothing to hold then)
    if std::fs::read(&locked).is_ok() {
        return;
    }
    // the layer as a host puts it over a directory
    let composed = || {
        ComposeAdapter::with_source_paths(
            FsAdapter::with_options(&dir, FsOptions::default()).unwrap(),
            |fs, n| Some(fs.path(n)),
        )
        .with_told_paths(|fs, n| Some(fs.written_path(n)))
    };
    let opened = format!(
        "warning READING (/notes.json): '{}' could not be read as json: Permission denied (os \
         error 13); it answers as a node with no children. Repair or unpack it: qua man READING",
        locked.display()
    );
    let value = format!(
        "warning READING (/notes.json): '{}' could not be read: Permission denied (os error \
         13); its value is null. Repair or unpack it: qua man READING",
        locked.display()
    );
    let _ = quarb::take_at_mount();
    let (values, lines) = told("/notes.json/keeper::", &composed());
    assert_eq!(values, [] as [&str; 0]);
    assert_eq!(lines, [opened.clone()]);
    let (values, lines) = told("/notes.json::", &composed());
    assert_eq!(values, ["null"]);
    assert_eq!(lines, [value.clone()]);
    // both in one run, in either order: one line, the opening's
    let (values, lines) = told("/notes.json | %(v = ::; k = /keeper::)", &composed());
    assert_eq!(values, ["%(v = null; k = null)"]);
    assert_eq!(lines, [opened.clone()]);
    let (values, lines) = told("/notes.json | %(k = /keeper::; v = ::)", &composed());
    assert_eq!(values, ["%(k = null; v = null)"]);
    assert_eq!(lines, [opened.clone()]);
    // while the mount stands the opening is told once, the probe
    // being remembered; the value is told of in every run that asks
    // it
    let a = composed();
    let (_, lines) = told("/notes.json::", &a);
    assert_eq!(lines, [value.clone()]);
    let (_, lines) = told("/notes.json/keeper::", &a);
    assert_eq!(lines, [opened]);
    let (_, lines) = told("/notes.json::", &a);
    assert_eq!(lines, [value]);
    let (_, lines) = told("/notes.json/keeper::", &a);
    assert_eq!(lines, [] as [&str; 0]);
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).unwrap();
}
