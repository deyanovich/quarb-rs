//! UNKNOWN_SOURCE (the user's ruling of 2026-12-01): where the root
//! holds named mounts, a path whose first step is a child step under
//! a name no source carries names no source, and the run says so with
//! the names there are. It answered nothing and said nothing: a
//! misspelt source's name read as an empty answer. Over an apex mount
//! a child that is not there is a missing node, and nothing is said.

use std::path::{Path, PathBuf};

fn dir(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("quarb-unknown-source-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.json"), r#"{"books": [{"t": "Candide"}]}"#).unwrap();
    std::fs::write(dir.join("authors.csv"), "name\nVoltaire\n").unwrap();
    std::fs::write(dir.join("m.model"), "node /shelf/item: /lib/books/*;\n").unwrap();
    dir
}

/// What qua answers and what it says beside the answer.
fn run(dir: &Path, args: &[&str]) -> (String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    )
}

const TWO: &str = "warning UNKNOWN_SOURCE (/libs): '/libs' names no mounted source; the sources: \
                   /lib, /authors. Name the source: qua man UNKNOWN_SOURCE";

#[test]
fn a_path_that_names_no_source_is_told() {
    let d = dir("told");
    // every way a path is walked: the nodes, a count an adapter
    // answers, a count as the walk goes, a projection
    for query in [
        "/libs/books/*",
        "/libs/books/* @| count",
        "/libs/books/* | ::t @| count",
        "/libs/books/*::t",
    ] {
        let (_, err) = run(&d, &[query, "lib.json", "authors.csv"]);
        assert_eq!(err, TWO, "{query}");
    }
    // a source alone under a written name is a named mount
    let (out, err) = run(&d, &["/libs @| count", "lib=lib.json"]);
    assert_eq!(out, "0");
    assert_eq!(
        err,
        "warning UNKNOWN_SOURCE (/libs): '/libs' names no mounted source; the sources: /lib. \
         Name the source: qua man UNKNOWN_SOURCE"
    );
    // the right side of a correlation, and a path inside a body: once
    // a name, however many threads walk it
    let (_, err) = run(
        &d,
        &[
            r#"/lib/books/* <=> /libs/row[::name = "x"] @| count"#,
            "lib.json",
            "authors.csv",
        ],
    );
    assert_eq!(err, TWO);
    let (_, err) = run(
        &d,
        &[
            "/authors/row | .n(^/libs/books/* @| count) | $.n",
            "lib.json",
            "authors.csv",
        ],
    );
    assert_eq!(err, TWO);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn what_is_there_is_not_told() {
    let d = dir("silent");
    for (query, sources, answer) in [
        // a source by its name; a child the source lacks is a
        // missing node, the source's own matter
        (
            "/lib/books/* @| count",
            &["lib.json", "authors.csv"][..],
            "1",
        ),
        (
            "/lib/nosuch/* @| count",
            &["lib.json", "authors.csv"][..],
            "0",
        ),
        // no first child step by a name: nothing to hold against
        ("/* @| count", &["lib.json", "authors.csv"][..], "2"),
        ("//books/* @| count", &["lib.json", "authors.csv"][..], "1"),
        // over an apex mount nothing is said
        ("/nosuch @| count", &["lib.json"][..], "0"),
        ("/nosuch/x", &["lib.json"][..], ""),
    ] {
        let mut args = vec![query];
        args.extend_from_slice(sources);
        let (out, err) = run(&d, &args);
        assert_eq!(out, answer, "{query}");
        assert_eq!(err, "", "{query}");
    }
    // a model's container stands at the root beside the sources
    let (out, err) = run(
        &d,
        &[
            "--model",
            "m.model",
            "/shelf/item @| count",
            "lib.json",
            "authors.csv",
        ],
    );
    assert_eq!((out.as_str(), err.as_str()), ("1", ""));
    let (_, err) = run(
        &d,
        &[
            "--model",
            "m.model",
            "/libs/item @| count",
            "lib.json",
            "authors.csv",
        ],
    );
    assert_eq!(err, TWO);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_warning_fails_a_run_that_asks_for_that() {
    let d = dir("fail");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(&d)
        .args([
            "--fail-on-warning",
            "/libs/books/*",
            "lib.json",
            "authors.csv",
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(3));
    // and it has its page
    let (page, _) = run(&d, &["man", "UNKNOWN_SOURCE"]);
    assert!(page.contains("UNKNOWN_SOURCE"), "{page}");
    assert!(page.contains("/lib/books/"), "{page}");
    let _ = std::fs::remove_dir_all(&d);
}
