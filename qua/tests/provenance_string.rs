//! The provenance string as its parts, each after its mark, and the
//! switches that ask for each part (the user's rulings of
//! 2026-12-23).
//!
//! The string: `?` and the place, the source's name, a colon and the
//! path under the source; `@` and the instant; `#` and the
//! identifier; `*`, `**` and `***` and the node, the ancestry and the
//! subtree digest. "The provenance string then becomes a string
//! composed of {source}{dpid}{instant}{digests}, and each component
//! is identified by a prefix - ?, #, @, *, **, ***."
//!
//! A source mounted alone is named all the same: "Provenance must be
//! agnostic to how a source was mounted. For apex mounts, it still
//! needs to record the mount string, and I would use the same mount
//! name for the provenance string".
//!
//! Digests by asking: "--prov writes no digest; we should have
//! separate --ancestor-digest, --node-digest, and --subtree-digest",
//! "ancestry-digest everywhere", "the full digest gets
//! --tree-digest", and "whether it's digest-only or not, it goes
//! in the same layer".

use std::path::{Path, PathBuf};

const SHELF: &str = r#"{"books":[
  {"title":"The Iliad","year":-750},
  {"title":"Candide","year":1759},
  {"title":"Emma","year":1815}
]}"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-provstr-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("shelf.json"), SHELF).unwrap();
    dir
}

/// Standard output and standard error, each trimmed, and whether the
/// run succeeded.
fn run(dir: &Path, args: &[&str], stdin: Option<&str>) -> (String, String, bool) {
    use std::io::Write as _;
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .arg("--reproducible")
        .args(args)
        .stdin(match stdin {
            Some(_) => std::process::Stdio::piped(),
            None => std::process::Stdio::null(),
        })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(text) = stdin {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

/// Standard output of a run that succeeds and tells nothing.
fn qua(dir: &Path, args: &[&str]) -> String {
    let (out, err, good) = run(dir, args, None);
    assert!(good, "{args:?}: {err}");
    assert_eq!(err, "", "{args:?}");
    out
}

/// The results of a run that prints a provenance layer under each:
/// the layer's lines, which stand indented, left out.
fn results(out: &str) -> String {
    out.lines()
        .filter(|line| !line.starts_with("    "))
        .collect::<Vec<_>>()
        .join("\n")
}

/// One digest of the node at `path`, by the node's own key.
fn digest(dir: &Path, key: &str, path: &str, source: &str) -> String {
    let out = qua(dir, &[&format!("{path} | :{key}"), source]);
    assert_eq!(out.len(), 64, "{out}");
    out
}

#[test]
fn a_source_mounted_alone_is_named() {
    let d = fixture("alone");
    // the name the source would take beside others, by `:source`
    // and in the string
    assert_eq!(qua(&d, &["/books/1 | :source", "shelf.json"]), "shelf");
    assert_eq!(
        qua(&d, &["/books/1 | :provenance", "shelf.json"]),
        "?shelf:/books/1"
    );
    assert_eq!(qua(&d, &["^ | :provenance", "shelf.json"]), "?shelf:/");
    // a value's entry: the property after the path
    assert_eq!(
        qua(
            &d,
            &[
                "/books/1 | .t(::title) | $.t:%provenance:text",
                "shelf.json"
            ]
        ),
        "?shelf:/books/1::title"
    );
    // the same node under a name: the string differs in the name
    // alone, and the path is the same
    assert_eq!(
        qua(&d, &["/lib/books/1 | :provenance", "lib=shelf.json"]),
        "?lib:/books/1"
    );
    assert_eq!(
        qua(&d, &["/lib/books/1 | :path", "lib=shelf.json"]),
        "/books/1"
    );
    assert_eq!(qua(&d, &["/books/1 | :path", "shelf.json"]), "/books/1");
    // the printed locator is the arbor's path, as before
    assert_eq!(qua(&d, &["/books/1", "shelf.json"]), "/books/1");
    assert_eq!(qua(&d, &["/lib/books/1", "lib=shelf.json"]), "/lib/books/1");
    // standard input
    let (out, err, good) = run(&d, &["/books/1 | :provenance"], Some(SHELF));
    assert!(good && err.is_empty(), "{err}");
    assert_eq!(out, "?stdin:/books/1");
    // with the instant, where the run does not hold it back: after
    // the path, before nothing else here
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(&d)
        .args([
            "--now",
            "2026-07-28T14:00:00Z",
            "^ | :provenance",
            "shelf.json",
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&out.stdout).trim().to_string();
    assert!(out.starts_with("?shelf:/@"), "{out}");
}

#[test]
fn a_digest_stands_where_its_switch_asks() {
    let d = fixture("switch");
    let (node, ancestry, subtree) = (
        digest(&d, "node-digest", "/books/1", "shelf.json"),
        digest(&d, "ancestry-digest", "/books/1", "shelf.json"),
        digest(&d, "subtree-digest", "/books/1", "shelf.json"),
    );
    assert_ne!(node, ancestry);
    // (the book's fields are nodes under it, so its subtree digest is
    // another than its node digest)
    assert_ne!(node, subtree);
    let q = "/books/1 | :provenance";
    // no switch, no digest
    assert_eq!(qua(&d, &[q, "shelf.json"]), "?shelf:/books/1");
    // each by its own, after its mark. (A digest's switch asks for
    // a provenance layer of digests under each result too: the string
    // that the query reads is the result, and the line under it the
    // entry of the layer, its digests alone.)
    assert_eq!(
        qua(&d, &["--node-digest", q, "shelf.json"]),
        format!("?shelf:/books/1*{node}\n    *{node}")
    );
    assert_eq!(
        results(&qua(&d, &["--ancestry-digest", q, "shelf.json"])),
        format!("?shelf:/books/1**{ancestry}")
    );
    assert_eq!(
        results(&qua(&d, &["--subtree-digest", q, "shelf.json"])),
        format!("?shelf:/books/1***{subtree}")
    );
    // the three, in their order whatever the switches' order
    assert_eq!(
        results(&qua(
            &d,
            &[
                "--subtree-digest",
                "--ancestry-digest",
                "--node-digest",
                q,
                "shelf.json"
            ]
        )),
        format!("?shelf:/books/1*{node}**{ancestry}***{subtree}")
    );
    // the record of an entry names the three, null where not asked
    assert_eq!(
        results(&qua(
            &d,
            &[
                "--ancestry-digest",
                "/books/1 | :%provenance | %($_:node-digest; $_:ancestry-digest; $_:subtree-digest)",
                "shelf.json"
            ]
        )),
        format!("%(node-digest = null; ancestry-digest = \"{ancestry}\"; subtree-digest = null)")
    );
    // the session's setting, in the query that reads the string
    assert_eq!(
        results(&qua(
            &d,
            &[
                "session(--node-digest) | /books/1 | :provenance",
                "shelf.json"
            ]
        )),
        format!("?shelf:/books/1*{node}")
    );
}

#[test]
fn the_layer_holds_what_was_asked() {
    let d = fixture("layer");
    let ancestry = digest(&d, "ancestry-digest", "/books/1", "shelf.json");
    let q = "/books/1::title";
    // `--prov`: the place, no digest
    assert_eq!(
        qua(&d, &["--prov", q, "shelf.json"]),
        "The Iliad\n    shelf:/books/1::title"
    );
    // the place and a digest
    assert_eq!(
        qua(&d, &["--prov", "--ancestry-digest", q, "shelf.json"]),
        format!("The Iliad\n    shelf:/books/1::title**{ancestry}")
    );
    // a digest's switch alone: a layer of digests
    assert_eq!(
        qua(&d, &["--ancestry-digest", q, "shelf.json"]),
        format!("The Iliad\n    **{ancestry}")
    );
    // the same as a document
    assert_eq!(
        qua(&d, &["--json", "--ancestry-digest", q, "shelf.json"]),
        format!(
            "{{\"results\": [\"The Iliad\"], \"provenance\": [[{{\"source\": null, \
             \"path\": null, \"field\": null, \"instant\": null, \"instant-from\": null, \
             \"dpid\": null, \"node-digest\": null, \"ancestry-digest\": \"{ancestry}\", \
             \"subtree-digest\": null, \"claim\": null, \"count\": null, \"at-most\": null, \
             \"query\": null}}]], \"mounts\": {{\"shelf\": \"shelf.json\"}}, \
             \"diagnostics\": []}}"
        )
    );
}

#[test]
fn the_file_beside_a_layer_names_the_source_and_seals_the_files() {
    let d = fixture("seal");
    let q = "/books/*::title";
    // a layer written apart: the place and a digest in one file
    qua(
        &d,
        &[
            "--json",
            "--prov=layer.json",
            "--node-digest",
            "--tree-digest",
            q,
            "shelf.json",
        ],
    );
    let layer = std::fs::read_to_string(d.join("layer.json")).unwrap();
    assert!(layer.contains(r#""source": "shelf""#), "{layer}");
    assert!(layer.contains(r#""node-digest": ""#), "{layer}");
    assert!(layer.contains(r#""ancestry-digest": null"#), "{layer}");
    let meta = std::fs::read_to_string(d.join("layer.json.meta.json")).unwrap();
    let file = quarb::file_digest(&d.join("shelf.json")).unwrap();
    let written = quarb::file_digest(&d.join("layer.json")).unwrap();
    let root = digest(&d, "subtree-digest", "^", "shelf.json");
    assert_eq!(file.len(), 64);
    // the source under its name, in the table and under each digest
    assert!(
        meta.contains(r#""mounts": {"shelf": "shelf.json"}"#),
        "{meta}"
    );
    assert!(
        meta.contains(&format!(r#""file-digests": {{"shelf": "{file}"}}"#)),
        "{meta}"
    );
    assert!(
        meta.contains(&format!(r#""tree-digests": {{"shelf": "{root}"}}"#)),
        "{meta}"
    );
    // the seal: the provenance layer's own file, and no answer's, which went to
    // the screen
    assert!(
        meta.contains(&format!(r#""provenance-digest": "{written}""#)),
        "{meta}"
    );
    assert!(!meta.contains("result-digest"), "{meta}");
    // a saved result with its layer: both files in the seal
    let (_, err, good) = run(&d, &["--save", "out.json", "--prov", q, "shelf.json"], None);
    assert!(good, "{err}");
    let meta = std::fs::read_to_string(d.join("out.prov.json.meta.json")).unwrap();
    let answer = quarb::file_digest(&d.join("out.json")).unwrap();
    let layer = quarb::file_digest(&d.join("out.prov.json")).unwrap();
    assert!(
        meta.contains(&format!(r#""provenance-digest": "{layer}""#)),
        "{meta}"
    );
    assert!(
        meta.contains(&format!(r#""result-digest": "{answer}""#)),
        "{meta}"
    );
    // a digest's switch beside a save: a layer of digests beside it
    let (_, err, good) = run(
        &d,
        &["--save", "dig.json", "--node-digest", q, "shelf.json"],
        None,
    );
    assert!(good, "{err}");
    let beside = std::fs::read_to_string(d.join("dig.prov.json")).unwrap();
    assert!(beside.contains(r#""node-digest": ""#), "{beside}");
    assert!(beside.contains(r#""source": null"#), "{beside}");
    assert!(beside.contains(r#""path": null"#), "{beside}");
    assert!(!beside.contains("shelf"), "{beside}");
    // the old switch's work has its new name, and is refused where
    // no such file is written
    let (_, err, good) = run(&d, &["--prov", "--tree-digest", q, "shelf.json"], None);
    assert!(!good);
    assert!(
        err.contains("--tree-digest writes the tree digest"),
        "{err}"
    );
}

#[test]
fn a_string_is_read_back_by_decode() {
    let d = fixture("decode");
    let q = "/books/1 | .t(::title) | $.t:%provenance:text | decode(provenance)";
    assert_eq!(
        qua(&d, &["--json", q, "shelf.json"]),
        r#"[[{"source": "shelf", "path": "/books/1", "field": "title"}]]"#
    );
    // with a digest, and a list whatever the number of entries
    let node = digest(&d, "node-digest", "/books/1", "shelf.json");
    assert_eq!(
        results(&qua(
            &d,
            &[
                "--node-digest",
                "/books/1 | :provenance | decode(provenance) | $_[1]:node-digest",
                "shelf.json"
            ]
        )),
        node
    );
    // what is no provenance string is null
    assert_eq!(
        qua(&d, &["= \"shelf\" | decode(provenance) | type"]),
        "null"
    );
}

#[test]
fn the_exports_lines_bear_the_digests_asked() {
    let d = fixture("export");
    let (node, ancestry) = (
        digest(&d, "node-digest", "/books/1", "shelf.json"),
        digest(&d, "ancestry-digest", "/books/1", "shelf.json"),
    );
    let q = "/books/1::title";
    let plain = qua(&d, &["--kaiv", q, "shelf.json"]);
    assert!(!plain.contains('*'), "{plain}");
    let one = qua(&d, &["--kaiv", "--ancestry-digest", q, "shelf.json"]);
    assert!(one.contains(&format!("**{ancestry}")), "{one}");
    assert!(!one.contains(&format!("*{node}")), "{one}");
    let two = qua(
        &d,
        &[
            "--kaiv",
            "--node-digest",
            "--ancestry-digest",
            q,
            "shelf.json",
        ],
    );
    assert!(two.contains(&format!("*{node}**{ancestry}")), "{two}");
}
