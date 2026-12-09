//! A target in double quotes is taken whole, a `?` inside it among
//! the rest (the user's ruling of 2026-12-01: the limit of the first
//! build is lifted, "quotes take the target whole" with no
//! exception). The first `?` of a target opened its options wherever
//! it stood, so a file whose name holds one could not be mounted:
//! `"what?.json"` was refused in so many words. The path goes on in
//! its quotes, every reader of a target's options passes over them,
//! and they come off where the path goes to the disk.

use std::path::{Path, PathBuf};

fn dir(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("quarb-quoted-target-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("q?dir")).unwrap();
    std::fs::write(dir.join("what?.json"), r#"{"n": 1}"#).unwrap();
    std::fs::write(dir.join("what?.csv"), "k,v\na,NA\n").unwrap();
    std::fs::write(dir.join("what?.txt"), "A line here.\n\nAnother one.\n").unwrap();
    std::fs::write(dir.join("q?dir/in.json"), r#"{"n": 2}"#).unwrap();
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
fn a_question_mark_in_quotes_is_the_paths_own() {
    let d = dir("own");
    for (query, source, answer) in [
        // a file, alone and under a name
        ("/n::", r#""what?.json""#, "1"),
        ("/x/n::", r#"x="what?.json""#, "1"),
        // the options follow the closing quote
        ("/row | ::v", r#""what?.csv"?null=NA"#, "null"),
        // a directory, its files grafted by the mount string
        ("/in.json/n::", r#""q?dir"?graft"#, "2"),
        // behind a reading, with its options or without
        ("^::n", r#"json2:"what?.json""#, "1"),
        ("//paragraph @| count", r#"text:"what?.txt""#, "2"),
        (
            "//paragraph @| count",
            r#"text:"what?.txt"?notes=omit"#,
            "2",
        ),
        ("//sentence @| count", r#"corpus:"what?.txt""#, "2"),
        ("/* @| count", r#"lines:"what?.txt""#, "3"),
    ] {
        let (ok, out, err) = run(&d, &[query, source]);
        assert!(ok, "{source}: {err}");
        assert_eq!(out, answer, "{source}");
    }
    // among several sources it takes its file's name, which a quoted
    // step reaches
    let (ok, out, err) = run(&d, &[r#"/"what?"/n::"#, r#""what?.json""#, "lib.json"]);
    assert!(ok, "{err}");
    assert_eq!(out, "1");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_model_mounts_one_and_resolves_it_beside_itself() {
    let d = dir("model");
    std::fs::create_dir_all(d.join("m")).unwrap();
    std::fs::rename(d.join("what?.json"), d.join("m/what?.json")).unwrap();
    std::fs::rename(d.join("what?.txt"), d.join("m/what?.txt")).unwrap();
    std::fs::write(
        d.join("m/q.model"),
        "mount w=\"what?.json\" t=text:\"what?.txt\";\n",
    )
    .unwrap();
    // run from the parent directory: the targets stand beside the
    // model, and are found there
    let (ok, out, err) = run(&d, &["--model", "m/q.model", "/w/n::"]);
    assert!(ok, "{err}");
    assert_eq!(out, "1");
    let (ok, out, err) = run(&d, &["--model", "m/q.model", "/t//paragraph @| count"]);
    assert!(ok, "{err}");
    assert_eq!(out, "2");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn outside_quotes_the_first_question_mark_opens_the_options() {
    let d = dir("bare");
    let (ok, _, err) = run(&d, &["/n::", "what?.json"]);
    assert!(!ok);
    assert!(err.contains(r#"unknown option ".json" on what"#), "{err}");
    // an option after the closing quote is held as any option is
    let (ok, _, err) = run(&d, &["/n::", r#""what?.json"?nosuch=1"#]);
    assert!(!ok);
    assert!(err.contains(r#"unknown option "nosuch=1""#), "{err}");
    let _ = std::fs::remove_dir_all(&d);
}
