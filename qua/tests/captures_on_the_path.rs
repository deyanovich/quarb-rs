//! A step's captures go with the path that made the match (spec:
//! the pattern comparison, the captures are "bound per thread and
//! carried like the capsa", and a predicate whose `==` matches "on a
//! step or after a pipe, binds its groups for the rest of the
//! pipeline"; the review of 2026-12-17, graph B9).
//!
//! They were kept by node in the run and handed to the thread made
//! at that node. So a match on a step that is not the path's last
//! bound nothing, the thread standing on another node, and a step of
//! another branch that tested the same node read a match it did not
//! make.
//!
//! Every value held here is what the tool printed when the work was
//! built, read against the spec's sentences before it was kept.

use std::path::{Path, PathBuf};

const SHELF: &str = r#"{"books": [
  {"title": "Faust", "year": 1808, "author": {"name": "Goethe"}},
  {"title": "Emma", "year": 1815, "author": {"name": "Austen"}}
]}"#;

fn fixture(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("quarb-path-captures-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("shelf.json"), SHELF).unwrap();
    dir
}

/// Standard output without its last line end, standard error
/// trimmed, and whether the run succeeded.
fn qua(dir: &Path, query: &str) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .env("HOME", dir)
        .current_dir(dir)
        .args([query, "shelf.json"])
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

fn held(dir: &Path, query: &str, out: &str, err: &str) {
    assert_eq!(
        qua(dir, query),
        (out.to_string(), err.to_string(), true),
        "{query}"
    );
}

/// A match on a step that is not the path's last binds its groups
/// for the thread at the path's end, by a child step, a property's
/// step and a deeper one.
#[test]
fn a_match_on_an_earlier_step_binds() {
    let d = fixture("a-match-on-an-earlier-step-binds");
    held(&d, "/books/*[::title == (/(F)aust/)] | $1", "F", "");
    held(&d, "/books/*[::title == (/(F)aust/)]/year | $1", "F", "");
    held(
        &d,
        "/books/*[::title == (/(F)aust/)]/author/name | $1",
        "F",
        "",
    );
    held(&d, "/books/*[::title == (/(F)aust/)]/year\\ | $1", "F", "");
    // a later step's own match is the path's last
    held(
        &d,
        "/books/*[::title == (/(F)aust/)]/author[::name == (/(G)oethe/)] | $1",
        "G",
        "",
    );
    // and a later step's predicate reads what the path carries
    held(
        &d,
        "/books/*[::title == (/(F)aust/)]/author[$1 = \"F\"]::name",
        "Goethe",
        "",
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A step of another branch reads no match it did not make.
#[test]
fn a_branch_reads_no_match_of_another() {
    let d = fixture("a-branch-reads-no-match-of-another");
    held(
        &d,
        "/books/*[::title == (/(F)aust/)]::year || /books/*[$1 = \"F\"]::title",
        WANT_FIRST_BRANCH,
        WANT_UNBOUND,
    );
    held(
        &d,
        "/books/*[$1 = \"F\"]::title || /books/*[::title == (/(F)aust/)]::year",
        WANT_SECOND_BRANCH,
        WANT_UNBOUND,
    );
    let _ = std::fs::remove_dir_all(&d);
}

const WANT_FIRST_BRANCH: &str = "1808";
const WANT_SECOND_BRANCH: &str = "1808";
const WANT_UNBOUND: &str = "warning UNBOUND_CAPTURE ($1): 2 reads of '$1' met threads on which no match has bound a group, and answered null; a match binds its groups where it keeps or drops a thread, in a step's predicate or after a pipe. Spell it another way: qua man UNBOUND_CAPTURE";
