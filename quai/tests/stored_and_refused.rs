//! Two lines of a session that did more than they say (the review of
//! 2026-12-17, frontends B4 and B5).
//!
//! `&N= | …` reads line N's stored result, "as it was when the line
//! ran, nothing run", and a node reference "serializes as" the text of
//! its locator (spec: Node references). Until 0.80 a reference inside
//! a stored record or list was written out bare, a path, so the line
//! answered the path's existence against whatever was then mounted.
//!
//! "A line that is refused leaves the sources as they were and takes
//! no label" (spec: The session's sources). Until 0.80 a mount line
//! whose definitions were refused had replaced the sources already.
//!
//! Every value held here is what the tool printed when the work was
//! built.
use std::io::Write;
use std::process::{Command, Stdio};

fn dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("quai-stored-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("works.json"),
        r#"{"works":[{"title":"Iliad"},{"title":"Odyssey"}]}"#,
    )
    .unwrap();
    std::fs::write(dir.join("more.json"), r#"{"x":[{"title":"Aeneid"}]}"#).unwrap();
    dir
}

/// A session fed its lines: standard output and standard error, each
/// folded to one line.
fn quai(dir: &std::path::Path, args: &[&str], lines: &str) -> (String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_quai"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(lines.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let fold = |b: &[u8]| {
        String::from_utf8_lossy(b)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    (fold(&out.stdout), fold(&out.stderr))
}

#[test]
fn a_stored_reference_is_read_as_its_text() {
    let d = dir("ref");
    let (out, err) = quai(
        &d,
        &["works.json"],
        "/works/*[1] | %(me = $$_; t = ::title)\n&1= | :me\n&1= | :me | type\n&1= | :t\n\
         /works/* | $$_ @| @\n&5= | ...\n/works/*[2] | $$_\n&7= | type\n",
    );
    assert_eq!(
        (out.as_str(), err.as_str()),
        (
            "quai — interactive Quarb over works.json (in-process). :help for commands, :quit (or Ctrl-D) to leave. %(me = /works/1; t = \"Iliad\") /works/1 text Iliad @(/works/1; /works/2) /works/1 /works/2 /works/2 text",
            ""
        )
    );
}

#[test]
fn a_stored_reference_runs_nothing_once_the_source_is_gone() {
    let d = dir("gone");
    let (out, err) = quai(
        &d,
        &["works.json"],
        "/works/*[1] | %(me = $$_; t = ::title)\nmount x=more.json\n&1= | :me\n&1= | :t\n",
    );
    assert_eq!(
        (out.as_str(), err.as_str()),
        (
            "quai — interactive Quarb over works.json (in-process). :help for commands, :quit (or Ctrl-D) to leave. %(me = /works/1; t = \"Iliad\") mounted: /x warning APEX_DROPPED (x=more.json): 'works.json' stood at the root with no name, an apex mount, and left the session: an apex mount stands alone, and 'x=more.json' was mounted over it; to have both, 'mount works=works.json x=more.json'. Mount both under names: man APEX_DROPPED /works/1 Iliad",
            ""
        )
    );
}

#[test]
fn a_refused_mount_line_leaves_the_sources() {
    let d = dir("refused");
    let (out, err) = quai(
        &d,
        &["works.json"],
        "def &a: /works;\nmount x=more.json; def &a: /x;\n/*\n&a/*::title\n\
         mount x=more.json; def &b: /x;\n/*\n&b/x/*::title\n",
    );
    assert_eq!(
        (out.as_str(), err.as_str()),
        (
            "quai — interactive Quarb over works.json (in-process). :help for commands, :quit (or Ctrl-D) to leave. /works Iliad Odyssey mounted: /x warning APEX_DROPPED (x=more.json): 'works.json' stood at the root with no name, an apex mount, and left the session: an apex mount stands alone, and 'x=more.json' was mounted over it; to have both, 'mount works=works.json x=more.json'. Mount both under names: man APEX_DROPPED /x Aeneid",
            "error SYNTAX (query): parsing definitions in the model cell: parse error: fragment '&a' is already defined"
        )
    );
}
