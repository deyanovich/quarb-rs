//! `?graft` in a mount string (the user's rulings of 2026-12-01): the
//! key with no value turns the grafting of a directory's files on for
//! that one mount, in every host and in a model file, where only the
//! command line's `--graft` could ("it works everywhere (it's the
//! mount-string)"). Naming the reading the grafts take,
//! `?graft=json2`, asks for the grafts too (it was refused without
//! the switch, in a sentence that called a directory one document).
//! `--no-graft` on the command line wins: the mount is refused, both
//! named.

use std::path::{Path, PathBuf};

fn dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-graft-option-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("docs")).unwrap();
    for n in 1..=3 {
        std::fs::write(
            dir.join(format!("docs/part_{n}.json")),
            format!(r#"{{"n": {n}, "items": [{{"k": "a{n}"}}, {{"k": "b{n}"}}]}}"#),
        )
        .unwrap();
    }
    std::fs::write(dir.join("lib.json"), r#"{"books": []}"#).unwrap();
    dir
}

fn run(dir: &Path, args: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    )
}

#[test]
fn the_mount_string_turns_the_graft_on() {
    let d = dir("on");
    let query = "/part_2.json/items/* | ::k";
    // a directory mounted plain lists its files and opens none
    let (ok, out, err) = run(&d, &[query, "docs"]);
    assert!(ok && out.is_empty(), "{out}\n{err}");
    // the mount string's own switch, as the command line's
    let (ok, out, err) = run(&d, &[query, "docs?graft"]);
    assert!(ok, "{err}");
    assert_eq!(out, "a2\nb2");
    let (_, flagged, _) = run(&d, &["--graft", query, "docs"]);
    assert_eq!(out, flagged);
    // beside another option, and under a name
    let (ok, out, err) = run(
        &d,
        &[
            "/d/part_3.json/items/* @| count",
            "d=docs?include=*.json&graft",
        ],
    );
    assert!(ok, "{err}");
    assert_eq!(out, "2");
    // naming the reading asks for the grafts too: the answer the
    // switch and the reading gave together
    let (ok, named, err) = run(&d, &["/part_2.json::n", "docs?graft=json2"]);
    assert!(ok, "{err}");
    let (_, both, _) = run(&d, &["--graft", "/part_2.json::n", "docs?graft=json2"]);
    assert_eq!(named, both);
    assert_eq!(named, "2");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_model_grafts_its_own_directory() {
    let d = dir("model");
    std::fs::write(d.join("m.model"), "mount docs=docs?graft;\n").unwrap();
    let (ok, out, err) = run(
        &d,
        &["--model", "m.model", "/docs/part_1.json/items/* | ::k"],
    );
    assert!(ok, "{err}");
    assert_eq!(out, "a1\nb1");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn what_the_option_is_refused_for() {
    let d = dir("refused");
    // the command line's `--no-graft` wins, and the mount is refused
    let (ok, _, err) = run(&d, &["--no-graft", "/*", "docs?graft"]);
    assert!(!ok);
    // (REFUSED at the mount: the source could be opened, and the run
    // forbids it; lang's reading of 2026-12-23 on the specification's
    // own word, "is refused". It was told as a source not opened.)
    assert_eq!(
        err.trim(),
        "error REFUSED (mount): refused: docs: the mount string asks for its documents to be \
         grafted ('?graft'), and --no-graft holds every boundary of this run closed; drop one \
         of the two"
    );
    // a source that is one document grafts none
    let (ok, _, err) = run(&d, &["/*", "lib.json?graft"]);
    assert!(!ok);
    assert!(
        err.contains(
            "lib.json: graft asks for the documents a mount holds to be grafted, and \
             graft=READING selects their reading"
        ),
        "{err}"
    );
    // the key takes a reading or nothing
    let (ok, _, err) = run(&d, &["/*", "docs?graft=on"]);
    assert!(!ok);
    assert!(
        err.contains(r#""on" names no reading a graft takes"#),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&d);
}
