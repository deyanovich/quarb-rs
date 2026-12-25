//! A parent step written after the root anchor prints apart from it.
//! The two characters together, `^\`, are the metadata step (spec:
//! the Metadata Step: "The root has no parent, so the parent
//! operator means nothing after the anchor: its rounded spelling
//! forms no metadata step"). `--expand` printed them together: the
//! canonical text of `^ \footnote` was `^\footnote`, another query
//! with another answer, and that of `^/..` did not parse (the review
//! of 2026-12-17, syntax B3).

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-root-parent-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("note.md"),
        "Sing, goddess, the anger of Achilles.[^1]\n\n[^1]: The first line of the Iliad.\n",
    )
    .unwrap();
    dir
}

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
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

#[test]
fn a_climb_from_the_root_prints_apart_from_the_anchor() {
    let d = fixture("climb");
    for query in [
        r"^ \footnote",
        r"^ \",
        "^/..",
        "^/../x",
        r"^ \\footnote",
        "^/...",
        r"def &f: \*; ^&f",
        r"//paragraph[^ \footnote]",
    ] {
        let (answer, err, good) = qua(&d, &[query, "text:note.md"]);
        assert!(good && answer.is_empty(), "{query}: {answer} {err}");
        let (printed, err, good) = qua(&d, &["--expand", query, "text:note.md"]);
        assert!(good, "{query}: {err}");
        assert!(!printed.contains(r"^\"), "{query}: {printed}");
        // the printed text is read back as the same query
        assert_eq!(
            qua(&d, &["--expand", &printed, "text:note.md"]),
            (printed.clone(), String::new(), true),
            "{query}"
        );
        assert_eq!(
            qua(&d, &[&printed, "text:note.md"]),
            (String::new(), String::new(), true),
            "{query}: {printed}"
        );
    }
    assert_eq!(
        qua(&d, &["--expand", r"^ \footnote", "text:note.md"]).0,
        r"^ \footnote"
    );
    // the metadata step is the two characters together, as before
    assert_eq!(
        qua(&d, &["--expand", r"^\footnote", "text:note.md"]).0,
        r"^\footnote"
    );
    assert_eq!(qua(&d, &[r"^\footnote", "text:note.md"]).0, "/footnote");
    assert_eq!(
        qua(&d, &[r"//paragraph[^\footnote]", "text:note.md"]).0,
        "/paragraph"
    );
    let _ = std::fs::remove_dir_all(&d);
}
