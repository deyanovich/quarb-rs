//! A node that a model elevates answers the provenance of the value
//! it was made from, as the tool shows it (spec: Elevation and
//! aliasing; the user's ruling of 2026-12-23, "Agreed on elevated
//! nodes: resolve to actual sources"): an entry for each origin of
//! that value in the sources the model mounts, as a value of several
//! origins answers. Until 0.80 such a node answered a derivation, the
//! word `model` and its container's name as its source.
//!
//! Two shelves are mounted under names, so that an entry names its
//! source, and their files bear set times, so that an entry's instant
//! is known. The answers are held by the parts of each entry (source,
//! path, field, instant and its rung, count, digest), and the
//! provenance string as the tool prints it, taken from its output:
//! its parts each after a mark, `name:/path::field@instant**digest`.

use std::path::{Path, PathBuf};

/// Two shelves of three books each, and one of twelve books of one
/// genre; the models over them.
fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-elevated-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("shelf3.json"),
        r#"{"books":[{"title":"The Iliad","genre":"epic"},{"title":"The Odyssey","genre":"epic"},{"title":"Works and Days","genre":"didactic"}]}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("more.json"),
        r#"{"books":[{"title":"The Aeneid","genre":"epic"},{"title":"Georgics","genre":"didactic"},{"title":"Odes","genre":"lyric"}]}"#,
    )
    .unwrap();
    let many: Vec<String> = (1..=12)
        .map(|i| format!(r#"{{"title":"Book {i} of the Iliad","genre":"epic"}}"#))
        .collect();
    std::fs::write(
        dir.join("many.json"),
        format!(r#"{{"books":[{}]}}"#, many.join(",")),
    )
    .unwrap();
    // (the shelves' times, the second the newer: the instant of an
    // entry is its file's)
    for (file, secs) in [("shelf3.json", SHELF_TIME), ("more.json", MORE_TIME)] {
        std::fs::File::options()
            .write(true)
            .open(dir.join(file))
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs))
            .unwrap();
    }
    for (name, statements) in [
        (
            "g.model",
            "node /genres/genre: /books/*::genre @| unique;\n",
        ),
        ("plain.model", "node /genres/genre: /books/*::genre;\n"),
        ("named.model", "node /genres/genre: /*/books/*::genre;\n"),
        (
            "literal.model",
            "node /marks/mark: ^ | \"read\";\nnode /genres/genre: /books/*::genre;\n",
        ),
        (
            "chain.model",
            "node /genres/genre: /*/books/*::genre;\nnode /kinds/kind: /genres/*::;\n",
        ),
        (
            "alias.model",
            "node /epics/book: /*/books/*[::genre = \"epic\"];\n",
        ),
    ] {
        std::fs::write(dir.join(name), statements).unwrap();
    }
    dir
}

const SHELVES: [&str; 2] = ["lib=shelf3.json", "other=more.json"];

/// When the two shelves were last written, in seconds:
/// 2020-01-02T03:04:05Z and 2021-06-07T08:09:10Z.
const SHELF_TIME: u64 = 1_577_934_245;
const MORE_TIME: u64 = 1_623_053_350;

/// Standard output's lines, with nothing on standard error.
fn run(dir: &Path, args: &[&str]) -> Vec<String> {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env_remove("QUARB_TRACK")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{args:?}: {err}");
    assert_eq!(err, "", "{args:?}");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .collect()
}

/// A query's lines over the two shelves under `model`, with the
/// instants held back.
fn qua(dir: &Path, model: &str, query: &str) -> Vec<String> {
    let mut args = vec!["--reproducible", "--model", model, query];
    args.extend(SHELVES);
    run(dir, &args)
}

/// The layer of a run written as a file (`--json --prov=FILE`), read
/// back: for each result the entries of its provenance, each as
/// `entry` writes it from the parts that `part` reads, `-` for a part
/// that is null.
fn layer_of(
    dir: &Path,
    args: &[&str],
    entry: impl Fn(&dyn Fn(&str) -> String) -> String,
) -> Vec<Vec<String>> {
    let mut all = vec!["--json", "--prov=layer.json"];
    all.extend(args);
    run(dir, &all);
    let text = std::fs::read_to_string(dir.join("layer.json")).unwrap();
    let _ = std::fs::remove_file(dir.join("layer.json"));
    let _ = std::fs::remove_file(dir.join("layer.json.meta.json"));
    let read: serde_json::Value =
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
    read.as_array()
        .unwrap_or_else(|| panic!("{text}"))
        .iter()
        .map(|result| {
            result
                .as_array()
                .unwrap_or_else(|| panic!("{text}"))
                .iter()
                .map(|e| {
                    entry(&|key: &str| match &e[key] {
                        serde_json::Value::Null => "-".to_string(),
                        serde_json::Value::String(text) => text.clone(),
                        other => other.to_string(),
                    })
                })
                .collect()
        })
        .collect()
}

/// [`layer_of`] with each entry as its source, its path, its field
/// and the rung of its instant.
fn layer(dir: &Path, args: &[&str]) -> Vec<Vec<String>> {
    layer_of(dir, args, |part| {
        format!(
            "{} {}::{} {}",
            part("source"),
            part("path"),
            part("field"),
            part("instant-from")
        )
    })
}

/// The entries of each node of `/genres` over the two shelves, as
/// `:@provenance` answers them: the sources, the paths and the
/// fields. `epic` stands in two books of the first shelf and one of
/// the second, `didactic` in one of each, `lyric` in one.
const ENTRIES: [&str; 3] = [
    r#"%(s = @("lib"; "lib"; "other"); p = @("/books/1"; "/books/2"; "/books/1"); f = @("genre"; "genre"; "genre"))"#,
    r#"%(s = @("lib"; "other"); p = @("/books/3"; "/books/2"); f = @("genre"; "genre"))"#,
    r#"%(s = @("other"); p = @("/books/3"); f = @("genre"))"#,
];

const PARTS: &str = "| :@provenance | %(s = :source; p = :path; f = :field)";

/// Each node answers an entry for each origin of its value, with its
/// source, and under the keys that read one component the first
/// entry's. A value read from such a node is led through it, and so
/// is the node of a constructor that reads an earlier container.
#[test]
fn an_elevated_node_answers_an_entry_for_each_origin_with_its_source() {
    let d = fixture("entries");
    assert_eq!(
        qua(&d, "named.model", &format!("/genres/* {PARTS}")),
        ENTRIES
    );
    assert_eq!(
        qua(
            &d,
            "named.model",
            "/genres/* | %(v = ::; s = :source; p = :path; first = (:%provenance | :path))"
        ),
        [
            r#"%(v = "epic"; s = "lib"; p = "/books/1"; first = "/books/1")"#,
            r#"%(v = "didactic"; s = "lib"; p = "/books/3"; first = "/books/3")"#,
            r#"%(v = "lyric"; s = "other"; p = "/books/3"; first = "/books/3")"#,
        ]
    );
    // a value read from such a node is led through it to the data
    assert_eq!(
        qua(&d, "named.model", &format!("/genres/*:: {PARTS}")),
        ENTRIES
    );
    // a model over a model: the second container's nodes lead through
    // the first's to the shelves
    assert_eq!(
        qua(&d, "chain.model", &format!("/kinds/* {PARTS}")),
        ENTRIES
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The layer that `--prov` writes is made when the run has ended, and
/// the model finds the origins then, by a run of its own: the layer
/// is the entries of each node's value, and every entry is resolved
/// under the options of the run that was asked. With the instants
/// not held back each answers its file's modification time, the
/// source's rung, the entries after the model's run as the first; and
/// `--reproducible` holds every one of them back.
#[test]
fn the_layer_of_elevated_nodes_is_resolved_under_the_runs_options() {
    let d = fixture("layer");
    let entries = |rung: &str| -> Vec<Vec<String>> {
        [
            vec![
                "lib /books/1::genre",
                "lib /books/2::genre",
                "other /books/1::genre",
            ],
            vec!["lib /books/3::genre", "other /books/2::genre"],
            vec!["other /books/3::genre"],
        ]
        .iter()
        .map(|node| node.iter().map(|e| format!("{e} {rung}")).collect())
        .collect()
    };
    let named = [
        "--model",
        "named.model",
        "/genres/*",
        SHELVES[0],
        SHELVES[1],
    ];
    assert_eq!(layer(&d, &named), entries("source"));
    let mut held = vec!["--reproducible"];
    held.extend(named);
    assert_eq!(layer(&d, &held), entries("-"));
    // one result as the terminal shows it: the node, and under it
    // the provenance string of its entries, with the instant where
    // the instants are not held back
    let printed = |held: &[&str]| {
        let mut args = held.to_vec();
        args.extend(["--prov", "--model", "named.model", "/genres/*[3]"]);
        args.extend(SHELVES);
        run(&d, &args)
    };
    assert_eq!(
        printed(&["--reproducible"]),
        ["/genres/genre[3]", "    other:/books/3::genre"]
    );
    assert_eq!(
        printed(&[]),
        [
            "/genres/genre[3]",
            "    other:/books/3::genre@2021-06-07T08:09:10Z"
        ]
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Over one source mounted alone, the three books of `shelf3.json`:
/// the source is the name the run gives the file, as for the books
/// themselves, the path the first entry's, the identifier null (a
/// JSON file keys nothing), the instant the file's time; the
/// provenance string names both entries, and the terminal prints it
/// under the node.
#[test]
fn an_elevated_node_over_one_source_mounted_alone() {
    let d = fixture("alone");
    let alone = |switches: &[&str], query: &str| {
        let mut args = switches.to_vec();
        args.extend(["--model", "g.model", query, "shelf3.json"]);
        run(&d, &args)
    };
    let keys = "/genres/genre[1] | %(s = :source; p = :path; d = :dpid; i = :instant; e = :elided; c = :claim)";
    assert_eq!(
        alone(&[], keys),
        [r#"%(s = "shelf3"; p = "/books/1"; d = null; i = 2020-01-02T03:04:05Z; e = 0; c = null)"#]
    );
    assert_eq!(
        alone(&["--reproducible"], keys),
        [r#"%(s = "shelf3"; p = "/books/1"; d = null; i = null; e = 0; c = null)"#]
    );
    assert_eq!(
        alone(&[], "/genres/genre[1] | :provenance"),
        [
            "?shelf3:/books/1::genre@2020-01-02T03:04:05Z;shelf3:/books/2::genre@2020-01-02T03:04:05Z"
        ]
    );
    assert_eq!(
        alone(&["--reproducible"], "/genres/genre[1] | :provenance"),
        ["?shelf3:/books/1::genre;shelf3:/books/2::genre"]
    );
    assert_eq!(
        alone(&["--prov"], "/genres/*"),
        [
            "/genres/genre[1]",
            "    shelf3:/books/1::genre@2020-01-02T03:04:05Z;shelf3:/books/2::genre@2020-01-02T03:04:05Z",
            "/genres/genre[2]",
            "    shelf3:/books/3::genre@2020-01-02T03:04:05Z",
        ]
    );
    // as the constructor's own values print
    assert_eq!(
        alone(&["--reproducible", "--prov"], "/genres/*")[1],
        run(
            &d,
            &[
                "--reproducible",
                "--prov",
                "/books/*::genre @| unique",
                "shelf3.json"
            ]
        )[1]
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The instant of an elevated node is the newest among its entries,
/// as of a value of several origins: `epic` stands in two books of
/// the shelf written in 2020 and in one of the shelf written in
/// 2021. The record holds the first entry's parts with that instant
/// and its rung; each entry keeps its own.
#[test]
fn the_instant_of_an_elevated_node_is_the_newest_of_its_entries() {
    let d = fixture("newest");
    let mut args = vec![
        "--model",
        "named.model",
        "/genres/* | %(v = ::; s = :source; p = :path; i = :instant; first = (:%provenance | :instant); from = (:%provenance | :instant-from); all = (:@provenance | :instant))",
    ];
    args.extend(SHELVES);
    assert_eq!(
        run(&d, &args),
        [
            r#"%(v = "epic"; s = "lib"; p = "/books/1"; i = 2021-06-07T08:09:10Z; first = 2021-06-07T08:09:10Z; from = "source"; all = @(2020-01-02T03:04:05Z; 2020-01-02T03:04:05Z; 2021-06-07T08:09:10Z))"#,
            r#"%(v = "didactic"; s = "lib"; p = "/books/3"; i = 2021-06-07T08:09:10Z; first = 2021-06-07T08:09:10Z; from = "source"; all = @(2020-01-02T03:04:05Z; 2021-06-07T08:09:10Z))"#,
            r#"%(v = "lyric"; s = "other"; p = "/books/3"; i = 2021-06-07T08:09:10Z; first = 2021-06-07T08:09:10Z; from = "source"; all = @(2021-06-07T08:09:10Z))"#,
        ]
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// An entry bears a digest only where the run asks for it: under
/// `--ancestry-digest` each entry of an elevated node bears the
/// ancestry digest of the node it names, the one `:ancestry-digest`
/// answers on that book, in the layer and after `**` in the string;
/// a plain `--prov` writes none.
#[test]
fn a_digest_asked_for_stands_on_each_entry_of_an_elevated_node() {
    let d = fixture("digest");
    let digests = |books: &str| qua(&d, "named.model", &format!("{books} | :ancestry-digest"));
    let (lib, other) = (digests("/lib/books/*"), digests("/other/books/*"));
    assert_eq!((lib.len(), other.len()), (3, 3));
    assert!(lib.iter().chain(&other).all(|digest| digest.len() == 64));
    let named = [
        "--model",
        "named.model",
        "/genres/*",
        SHELVES[0],
        SHELVES[1],
    ];
    let digest_of = |switches: &[&str]| {
        let mut args = vec!["--reproducible"];
        args.extend(switches);
        args.extend(named);
        layer_of(&d, &args, |part| {
            format!(
                "{} {} {}",
                part("source"),
                part("path"),
                part("ancestry-digest")
            )
        })
    };
    assert_eq!(
        digest_of(&["--ancestry-digest"]),
        [
            vec![
                format!("lib /books/1 {}", lib[0]),
                format!("lib /books/2 {}", lib[1]),
                format!("other /books/1 {}", other[0]),
            ],
            vec![
                format!("lib /books/3 {}", lib[2]),
                format!("other /books/2 {}", other[1]),
            ],
            vec![format!("other /books/3 {}", other[2])],
        ]
    );
    assert_eq!(
        digest_of(&[]),
        [
            vec!["lib /books/1 -", "lib /books/2 -", "other /books/1 -"],
            vec!["lib /books/3 -", "other /books/2 -"],
            vec!["other /books/3 -"],
        ]
    );
    // the string under each node, the digest after its two stars
    let mut args = vec!["--reproducible", "--prov", "--ancestry-digest"];
    args.extend(named);
    assert_eq!(
        run(&d, &args),
        [
            "/genres/genre[1]".to_string(),
            format!(
                "    lib:/books/1::genre**{};lib:/books/2::genre**{};other:/books/1::genre**{}",
                lib[0], lib[1], other[0]
            ),
            "/genres/genre[2]".to_string(),
            format!(
                "    lib:/books/3::genre**{};other:/books/2::genre**{}",
                lib[2], other[1]
            ),
            "/genres/genre[3]".to_string(),
            format!("    other:/books/3::genre**{}", other[2]),
        ]
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A node made from a literal has no origin: no entry, in the query
/// and in the layer, and null under every key.
#[test]
fn a_node_made_from_a_literal_has_no_entry() {
    let d = fixture("literal");
    let one = |query: &str| {
        run(
            &d,
            &[
                "--reproducible",
                "--model",
                "literal.model",
                query,
                "shelf3.json",
            ],
        )
    };
    assert_eq!(one("/marks/*::"), ["read"]);
    assert_eq!(one("/marks/* | :@provenance"), ["@()"]);
    assert_eq!(
        one("/marks/* | %(s = :source; p = :path; i = :instant; t = :provenance)"),
        ["%(s = null; p = null; i = null; t = null)"]
    );
    assert_eq!(
        layer(&d, &["--model", "literal.model", "/marks/*", "shelf3.json"]),
        [Vec::<String>::new()]
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The engine bounds the origins a value keeps and stands an entry
/// for many past the bound: what it answers for the value, the node
/// answers. Twelve books of one genre are one entry, the node above
/// them with their count; under `--origins all` an entry each, in the
/// query and in the layer made after the run. So with `unique` in the
/// constructor, where the engine joins the twelve, and without it,
/// where the model does.
#[test]
fn past_the_bound_the_node_answers_the_entry_that_stands_for_many() {
    let d = fixture("many");
    let many = |switches: &[&str], model: &str, query: &str| {
        let mut args = vec!["--reproducible"];
        args.extend(switches);
        args.extend(["--model", model, query, "many.json"]);
        run(&d, &args)
    };
    let counted = "/genres/* | :@provenance | %(p = :path; f = :field; n = :count)";
    for model in ["g.model", "plain.model"] {
        assert_eq!(
            many(&[], model, counted),
            [r#"%(p = @("/books"); f = @(null); n = @(12))"#],
            "{model}"
        );
        assert_eq!(
            many(
                &["--origins", "all"],
                model,
                "/genres/* | :@provenance | :path | count"
            ),
            ["12"],
            "{model}"
        );
    }
    let all = layer(
        &d,
        &[
            "--reproducible",
            "--origins",
            "all",
            "--model",
            "g.model",
            "/genres/*",
            "many.json",
        ],
    );
    assert_eq!(all.iter().map(Vec::len).collect::<Vec<_>>(), [12]);
    // the string of the entry that stands for many: the node above
    // them and their count after `×`
    assert_eq!(
        many(&["--prov"], "g.model", "/genres/*"),
        ["/genres/genre[1]", "    many:/books×12"]
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// An aliased node is its base node under a role and answers that
/// node's provenance, as before: one entry, its own, with no field.
#[test]
fn an_aliased_node_answers_its_base_nodes_provenance() {
    let d = fixture("alias");
    let roles = qua(&d, "alias.model", &format!("/epics/* {PARTS}"));
    assert_eq!(
        roles,
        qua(
            &d,
            "alias.model",
            &format!("/*/books/*[::genre = \"epic\"] {PARTS}")
        )
    );
    assert_eq!(
        roles,
        [
            r#"%(s = @("lib"); p = @("/books/1"); f = @(null))"#,
            r#"%(s = @("lib"); p = @("/books/2"); f = @(null))"#,
            r#"%(s = @("other"); p = @("/books/1"); f = @(null))"#,
        ]
    );
    assert_eq!(
        qua(&d, "alias.model", "/epics/* | %(s = :source; p = :path)"),
        [
            r#"%(s = "lib"; p = "/books/1")"#,
            r#"%(s = "lib"; p = "/books/2")"#,
            r#"%(s = "other"; p = "/books/1")"#,
        ]
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A container is the model's own node: the model made it, and it
/// was read from no source, as a node made from a literal. It
/// answers an empty provenance (spec: Elevation and aliasing, "So
/// does the container"): null under every key, no entry in the query
/// and in the layer, over one source mounted alone and over two
/// under names. Until this was ruled it answered its place as its
/// path, the lone source's name as its source and the file's time
/// as its instant, `?shelf3:/genres@2020-01-02T03:04:05Z`, and under
/// names the moment of reading.
///
/// What it is beside its provenance stands as it stood: it is a top
/// of the forest beside the mounts, it prints as its place, and a
/// reference to it is that place; and so of an elevated node.
#[test]
fn a_container_answers_an_empty_provenance_and_keeps_its_place() {
    let d = fixture("tops");
    let keys = "/genres | %(s = :source; p = :path; i = :instant; d = :dpid; t = :provenance)";
    let alone = |switches: &[&str], query: &str| {
        let mut args = switches.to_vec();
        args.extend(["--model", "g.model", query, "shelf3.json"]);
        run(&d, &args)
    };
    let mut named = vec!["--model", "named.model", keys];
    named.extend(SHELVES);
    assert_eq!(
        [
            alone(&[], keys),
            run(&d, &named),
            alone(&[], "/genres | :@provenance"),
            alone(&[], "/genres:::n-rows | :@provenance"),
            alone(&["--prov"], "/genres"),
            alone(&[], "/genres || /books/1::title"),
        ],
        [
            vec!["%(s = null; p = null; i = null; d = null; t = null)"],
            vec!["%(s = null; p = null; i = null; d = null; t = null)"],
            vec!["@()"],
            // (a value read at the container, the number of its
            // members, was read from no source either)
            vec!["@()"],
            // (the node as the terminal prints it, and an empty line
            // of provenance under it)
            vec!["/genres", ""],
            vec!["/genres", "The Iliad"],
        ]
    );
    assert_eq!(
        layer(&d, &["--model", "g.model", "/genres", "shelf3.json"]),
        [Vec::<String>::new()]
    );
    assert_eq!(
        qua(&d, "named.model", "/* @| tree(--depth=1)"),
        [
            "lib",
            "└── books",
            "other",
            "└── books",
            "genres",
            "└── genre ×3"
        ]
    );
    let places = ["/genres/genre[1]", "/genres/genre[2]", "/genres/genre[3]"];
    assert_eq!(qua(&d, "named.model", "/genres/* | .g | $$.g"), places);
    // (references: threads that stand on the nodes among values)
    assert_eq!(
        qua(&d, "named.model", "/genres/* || /lib/books/1::title"),
        [places[0], places[1], places[2], "The Iliad"]
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The shelves of the entries that stand for many elevated nodes,
/// beside the others: `twelve.json`, twelve books of a genre each,
/// and `again.json`, twelve more of the same genres; `pairs.json`,
/// two books of each of twelve genres; `uneven.json`, twenty-seven
/// books of two genres, two of the first then one of the second,
/// and eight books of a genre each; `picked.json`, twenty-seven
/// genres of which two sort before `m` and the third after it, nine
/// times over.
fn many_fixture(tag: &str) -> PathBuf {
    let dir = fixture(tag);
    let shelf = |books: Vec<(String, String)>| -> String {
        let books: Vec<String> = books
            .into_iter()
            .map(|(title, genre)| format!(r#"{{"title":"{title}","genre":"{genre}"}}"#))
            .collect();
        format!(r#"{{"books":[{}]}}"#, books.join(","))
    };
    // twelve books, a genre each
    std::fs::write(
        dir.join("twelve.json"),
        shelf(
            (1..=12)
                .map(|i| (format!("Book {i}"), format!("genre {i}")))
                .collect(),
        ),
    )
    .unwrap();
    // twelve more of the same twelve genres
    std::fs::write(
        dir.join("again.json"),
        shelf(
            (1..=12)
                .map(|i| (format!("Scroll {i}"), format!("genre {i}")))
                .collect(),
        ),
    )
    .unwrap();
    // twenty-four books, two of each of twelve genres
    std::fs::write(
        dir.join("pairs.json"),
        shelf(
            (1..=24)
                .map(|i| (format!("Book {i}"), format!("genre {}", (i + 1) / 2)))
                .collect(),
        ),
    )
    .unwrap();
    // twenty-seven books of two genres, two of the first then one of
    // the second, nine times over; then eight books of a genre each
    std::fs::write(
        dir.join("uneven.json"),
        shelf(
            (1..=27)
                .map(|i| {
                    (
                        format!("Book {i}"),
                        if i % 3 == 0 { "didactic" } else { "epic" }.to_string(),
                    )
                })
                .chain((1..=8).map(|i| (format!("Tract {i}"), format!("genre {i}"))))
                .collect(),
        ),
    )
    .unwrap();
    // twenty-seven genres, two kept then one left, nine times over
    std::fs::write(
        dir.join("picked.json"),
        shelf(
            (1..=27)
                .map(|i| {
                    (
                        format!("Book {i}"),
                        format!("{} {i:02}", if i % 3 == 0 { "z" } else { "a" }),
                    )
                })
                .collect(),
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("both.model"),
        "node /genres/genre: /books/*::genre;\nnode /titles/title: /books/*::title;\n",
    )
    .unwrap();
    dir
}

/// The parts of the entries of a query's one answer: the sources,
/// the paths, the counts and whether a count is an upper bound.
fn counted(
    dir: &Path,
    switches: &[&str],
    model: &str,
    query: &str,
    sources: &[&str],
) -> Vec<String> {
    let query =
        format!("{query} | :@provenance | %(s = :source; p = :path; n = :count; m = :at-most)");
    let mut args = vec!["--reproducible"];
    args.extend(switches);
    args.extend(["--model", model, query.as_str()]);
    args.extend(sources);
    run(dir, &args)
}

/// The answer and, under it, the provenance string of its entries.
fn printed(
    dir: &Path,
    switches: &[&str],
    model: &str,
    query: &str,
    sources: &[&str],
) -> Vec<String> {
    let mut args = vec!["--reproducible", "--prov"];
    args.extend(switches);
    args.extend(["--model", model, query]);
    args.extend(sources);
    run(dir, &args)
}

/// Past the bound of its origins a value keeps a count of its data
/// points, and the entry that stands for them names the actual
/// sources where the data points are nodes that a model elevated, as
/// the entries of one such node do (the user's words of 2026-12-23,
/// "Agreed on elevated nodes: resolve to actual sources"): an entry
/// for each source, the count of the data points that the nodes were
/// made from, and the path those share. A count of twelve such nodes
/// answered the model's layer until then, the container and the
/// number of the nodes, `/genres×12`, whatever they were made from.
///
/// Twelve nodes of a book each are twelve books of the one shelf;
/// twelve nodes of two books each are twenty-four; over two shelves
/// under names, an entry for each; and the nodes of two containers
/// made from the same twelve books, their genres and their titles,
/// are those twelve books, each once.
#[test]
fn an_entry_for_many_elevated_nodes_names_the_actual_sources() {
    let d = many_fixture("many-nodes");
    let count = "/genres/*:: @| count";
    let both = "/genres/*:: || /titles/*:: @| count";
    let shelves = ["lib=twelve.json", "other=again.json"];
    assert_eq!(
        [
            printed(&d, &[], "plain.model", count, &["twelve.json"]),
            printed(&d, &[], "plain.model", count, &["pairs.json"]),
            printed(&d, &[], "named.model", count, &shelves),
            printed(&d, &[], "both.model", both, &["twelve.json"]),
        ],
        [
            vec!["12", "    twelve:/books×12"],
            vec!["12", "    pairs:/books×24"],
            vec!["12", "    lib:/books×12;other:/books×12"],
            vec!["24", "    twelve:/books×12"],
        ]
    );
    assert_eq!(
        [
            counted(&d, &[], "plain.model", count, &["twelve.json"]),
            counted(&d, &[], "plain.model", count, &["pairs.json"]),
            counted(&d, &[], "named.model", count, &shelves),
            counted(&d, &[], "both.model", both, &["twelve.json"]),
        ],
        [
            vec![r#"%(s = @("twelve"); p = @("/books"); n = @(12); m = @(false))"#],
            vec![r#"%(s = @("pairs"); p = @("/books"); n = @(24); m = @(false))"#],
            vec![
                r#"%(s = @("lib"; "other"); p = @("/books"; "/books"); n = @(12; 12); m = @(false; false))"#
            ],
            vec![r#"%(s = @("twelve"); p = @("/books"); n = @(12); m = @(false))"#],
        ]
    );
    // under a bound that holds them all, an entry a datum, as before
    let all = printed(
        &d,
        &["--origins", "all"],
        "plain.model",
        count,
        &["pairs.json"],
    );
    assert_eq!(all[0], "12");
    assert_eq!(all[1].matches("::genre").count(), 24, "{all:?}");
    assert!(!all[1].contains('×'), "{all:?}");
    let _ = std::fs::remove_dir_all(&d);
}

/// The count is of the data points, each once where the nodes' own
/// sets tell them apart. Where a node's own set is a count of points
/// it knows by their range alone, as the genre of eighteen books
/// spread unevenly, another node's points in that range may be among
/// them: the count is an upper bound then, `≤`, as the count of two
/// such values joined is.
#[test]
fn a_count_of_nodes_whose_points_may_overlap_is_an_upper_bound() {
    let d = many_fixture("upper");
    let count = "/genres/*:: @| count";
    assert_eq!(
        [
            printed(&d, &[], "plain.model", count, &["uneven.json"]),
            counted(&d, &[], "plain.model", count, &["uneven.json"]),
            // (the two uneven genres alone, within the bound: the
            // same rule, as it stood)
            printed(
                &d,
                &[],
                "plain.model",
                "/genres/*[..2]:: @| count",
                &["uneven.json"]
            ),
        ],
        [
            vec!["10", "    uneven:/books×≤35"],
            vec![r#"%(s = @("uneven"); p = @("/books"); n = @(35); m = @(true))"#],
            vec!["2", "    uneven:/books×≤27"],
        ]
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The data points are counted as the nodes come in, so the count
/// needs no list of the nodes: eighteen nodes picked unevenly out of
/// twenty-seven, which a set of origins knows by their range alone,
/// are the eighteen books they were made from, and the twenty-seven
/// in their order are their twenty-seven. (Both answered their
/// container, `/genres×18` and `/genres×27`.)
#[test]
fn nodes_a_set_knows_by_their_range_alone_are_their_data_points_too() {
    let d = many_fixture("range");
    let picked = "/genres/*[:: < \"m\"]:: @| count";
    let count = "/genres/*:: @| count";
    assert_eq!(
        [
            printed(&d, &[], "plain.model", picked, &["picked.json"]),
            counted(&d, &[], "plain.model", picked, &["picked.json"]),
            printed(&d, &[], "plain.model", count, &["picked.json"]),
            counted(&d, &[], "plain.model", count, &["picked.json"]),
        ],
        [
            vec!["18", "    picked:/books×18"],
            vec![r#"%(s = @("picked"); p = @("/books"); n = @(18); m = @(false))"#],
            vec!["27", "    picked:/books×27"],
            vec![r#"%(s = @("picked"); p = @("/books"); n = @(27); m = @(false))"#],
        ]
    );
    let _ = std::fs::remove_dir_all(&d);
}
