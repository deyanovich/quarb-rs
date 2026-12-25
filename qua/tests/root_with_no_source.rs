//! A query that opens at the root named, `^ | ...`, and reads the
//! root or steps from it needs a source, as `/a` does: with none it
//! is refused in the words `/a` is refused in. It ran on an empty
//! root, where `^ | /a` printed nothing and `^ | ::title` a null
//! under a warning that named "the one node read" (the backlog's
//! WI24; the test of a source read the query's first path alone).
//!
//! What reads nothing of the root runs with no source: a value
//! computed there, a count of its one thread, and the walk of a
//! document that the query itself grafted.
//!
//! Every line held here is what the tool printed when the work was
//! built.

use std::path::{Path, PathBuf};

fn scratch(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("quarb-root-no-source-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Standard output, standard error and whether the run succeeded,
/// with no source named and nothing on standard input.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

const NO_INPUT: &str = "Error: no input: standard input is empty — give a directory, a file, or \
    pipe a document; an expression head '= expr' runs without one";

#[test]
fn a_step_or_a_read_at_the_root_is_refused_as_a_path_is() {
    let d = scratch("refused");
    // the words a path with no source is refused in
    let (out, err, good) = qua(&d, &["/a"]);
    assert_eq!((out.as_str(), err.as_str(), good), ("", NO_INPUT, false));
    for query in [
        "^ | /a",
        "^ | ::title",
        "^",
        "^ | %(t = ::title)",
        "^ | [::x = 1]",
        "^ | (/a @| count)",
        "^ | upper(::title)",
        "^ | 1 + 1 | ::title",
    ] {
        let (out, err, good) = qua(&d, &[query]);
        assert_eq!(
            (out.as_str(), err.as_str(), good),
            ("", NO_INPUT, false),
            "{query}"
        );
    }
}

#[test]
fn what_reads_nothing_of_the_root_runs_with_no_source() {
    let d = scratch("runs");
    for (query, printed) in [
        ("^ | 1 + 1", "2"),
        ("^ @| count", "1"),
        (r#"^ | "{\"a\": [1, 2]}" | graft(json) | /a/*::"#, "1\n2"),
        ("= 1 + 1", "2"),
    ] {
        let (out, err, good) = qua(&d, &[query]);
        assert_eq!(
            (out.as_str(), err.as_str(), good),
            (printed, "", true),
            "{query}"
        );
    }
}
