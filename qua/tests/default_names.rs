//! A source with no name beside others is mounted under its file's
//! name without the extension, whatever stands around the path in
//! its mount string (spec: Mounting, "a default the tool takes from
//! its reference syntax (a file's name without its extension)";
//! Mount Strings, "one text means one thing wherever it is written",
//! "the place a source is mounted at is a name").
//!
//! The command line took the stem of the whole mount string, so a
//! reading in front and the options entered the name:
//! `text:proem.txt` stood at `/text:proem`, a name no bare step
//! spells, and `t.csv?null=N.A` at `/t.csv?null=N`, where a session's
//! mount line names the two `/proem` and `/t` (the review of
//! 2026-12-17, frontends B6).

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("quarb-default-names-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("works.json"), r#"{"works":[{"title":"Iliad"}]}"#).unwrap();
    std::fs::write(
        dir.join("proem.txt"),
        "Sing, goddess, the wrath of Achilles.\n\nMany a brave soul did it send to Hades.\n",
    )
    .unwrap();
    std::fs::write(dir.join("t.csv"), "title,lines\nIliad,N.A\n").unwrap();
    dir
}

/// Standard output and standard error, each without its last line
/// end.
fn qua(dir: &Path, args: &[&str]) -> (String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim_end().to_string(),
        String::from_utf8_lossy(&out.stderr).trim_end().to_string(),
    )
}

#[test]
fn a_reading_in_front_is_no_part_of_the_name() {
    let d = fixture("reading");
    assert_eq!(
        qua(&d, &["/*", "works.json", "text:proem.txt"]),
        ("/works\n/proem".to_string(), String::new())
    );
    // the name is one a bare step spells
    let (out, err) = qua(&d, &["/proem/* @| count", "works.json", "text:proem.txt"]);
    assert_eq!((out.as_str(), err.as_str()), ("2", ""));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_options_are_no_part_of_the_name() {
    let d = fixture("options");
    assert_eq!(
        qua(&d, &["/*", "works.json", "t.csv?null=N.A"]),
        ("/works\n/t".to_string(), String::new())
    );
    // and they are still the source's: the cell reads as null
    let (out, err) = qua(
        &d,
        &["/t/row[1]::lines | type", "works.json", "t.csv?null=N.A"],
    );
    assert_eq!((out.as_str(), err.as_str()), ("null", ""));
    let _ = std::fs::remove_dir_all(&d);
}
