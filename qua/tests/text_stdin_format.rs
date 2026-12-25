//! The text reading of a document that no name declares: one on
//! standard input, or a file with no ending. `?format=` names its
//! notation (the Readings: "`?format=` as the explicit override"),
//! and so do the tool's `--format` and the flags that name one. It
//! was read as plain prose whatever was said, two paragraphs where
//! the file `s.md` gives a section and a paragraph.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SONGS: &str = "# Songs\n\nA line.\n";

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-text-stdin-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("s.md"), SONGS).unwrap();
    std::fs::write(dir.join("noending"), SONGS).unwrap();
    dir
}

/// A run in `dir` with `input` on standard input: what it printed,
/// and what it said.
fn run(dir: &Path, args: &[&str], input: Option<&str>) -> (String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_qua"))
        .args(args)
        .current_dir(dir)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(text) = input {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim_end().to_string(),
        String::from_utf8_lossy(&out.stderr).trim_end().to_string(),
    )
}

const KINDS: &str = "//* | :kind";

#[test]
fn a_format_names_the_notation_of_standard_input() {
    let dir = scratch("option");
    let file = run(&dir, &[KINDS, "text:s.md"], None);
    assert_eq!(file, ("section\nparagraph".to_string(), String::new()));
    assert_eq!(
        run(&dir, &[KINDS, "text:-?format=markdown"], Some(SONGS)),
        file
    );
    // with none named the document is plain prose, as before
    assert_eq!(
        run(&dir, &[KINDS, "text:-"], Some(SONGS)),
        ("paragraph\nparagraph".to_string(), String::new())
    );
    // a file with no ending, and a file whose ending says otherwise
    assert_eq!(
        run(&dir, &[KINDS, "text:noending?format=markdown"], None),
        file
    );
    assert_eq!(
        run(&dir, &[KINDS, "text:s.md?format=text"], None),
        ("paragraph\nparagraph".to_string(), String::new())
    );
    // HTML on standard input
    let page = "<html><body><h1>Songs</h1><p>A line.</p></body></html>";
    assert_eq!(
        run(&dir, &[KINDS, "text:-?format=html"], Some(page)),
        ("section\nparagraph".to_string(), String::new())
    );
}

#[test]
fn the_tools_flags_name_it_too() {
    let dir = scratch("flags");
    let file = run(&dir, &[KINDS, "text:s.md"], None);
    assert_eq!(
        run(&dir, &["--markdown", KINDS, "text:-"], Some(SONGS)),
        file
    );
    assert_eq!(
        run(
            &dir,
            &["--format", "markdown", KINDS, "text:-"],
            Some(SONGS)
        ),
        file
    );
    assert_eq!(
        run(&dir, &["--format", "md", KINDS, "t=text:-"], Some(SONGS)).1,
        ""
    );
    // the mount string's own word stands over the flag's
    assert_eq!(
        run(
            &dir,
            &["--markdown", KINDS, "text:-?format=text"],
            Some(SONGS)
        ),
        ("paragraph\nparagraph".to_string(), String::new())
    );
    // the koine route takes the flag the same way
    let (out, err) = run(
        &dir,
        &["--markdown", "//section @| count", "koine:-"],
        Some(SONGS),
    );
    assert_eq!((out.as_str(), err.as_str()), ("1", ""));
    // `corpus:` is handed none: it takes `format=` for a treebank
    // and for USFM alone, and reads the document as before
    let (out, err) = run(
        &dir,
        &["--markdown", "//paragraph @| count", "corpus:-"],
        Some(SONGS),
    );
    assert_eq!((out.as_str(), err.as_str()), ("2", ""));
}
