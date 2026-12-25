//! A URL is no file's name (spec: Mount Strings, "A word and `://`
//! open a URL, which is taken whole, whatever its scheme"). A URL
//! of a scheme no source of the build opens went to the opener's
//! last door, which reads a file: the refusal told of a missing file
//! ("reading https://…", "No such file or directory"), and a file
//! whose path the URL spells was opened by it (the review of
//! 2026-12-17, frontends B16).
//!
//! Every URL here is at 127.0.0.1, port 1; nothing is fetched.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-url-no-file-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Standard output, standard error and whether the run succeeded.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env_remove("QUARB_OFFLINE")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim_end().to_string(),
        String::from_utf8_lossy(&out.stderr).trim_end().to_string(),
        out.status.success(),
    )
}

#[test]
fn a_url_no_source_opens_is_told_as_a_url() {
    let d = fixture("told");
    for (target, scheme) in [
        ("https://127.0.0.1:1/x.json", "https"),
        ("ftp://127.0.0.1:1/x.json", "ftp"),
        ("nosuch://127.0.0.1:1/x.json", "nosuch"),
    ] {
        assert_eq!(
            qua(&d, &["/x", target]),
            (
                String::new(),
                format!(
                    "error SYNTAX (mount): parse error: {target}: a URL, and no source of this \
                     build opens at '{scheme}://'; a file whose name opens so is written with \
                     './' in front"
                ),
                false
            ),
            "{target}"
        );
    }
    // under a reading the target behind it is the URL
    let (out, err, ok) = qua(&d, &["/x", "text:nosuch://127.0.0.1:1/x.md"]);
    assert!(!ok && out.is_empty(), "{out}");
    assert!(
        err.contains("a URL, and no source of this build opens at 'nosuch://'"),
        "{err}"
    );
    // a password in the URL is not printed
    let (_, err, ok) = qua(&d, &["/x", "ftp://reader:sesame@127.0.0.1:1/x.json"]);
    assert!(!ok);
    assert!(err.contains("ftp://reader:***@127.0.0.1:1/x.json"), "{err}");
    assert!(!err.contains("sesame"), "{err}");
    let _ = std::fs::remove_dir_all(&d);
}

/// The file whose path a URL spells is not opened by the URL, and is
/// opened by its path.
#[test]
fn the_file_a_url_spells_is_opened_by_its_path_alone() {
    let d = fixture("spelt");
    std::fs::create_dir_all(d.join("nosuch:").join("h")).unwrap();
    std::fs::write(
        d.join("nosuch:").join("h").join("x.json"),
        r#"{"works":[{"title":"Iliad"}]}"#,
    )
    .unwrap();
    let (out, err, ok) = qua(&d, &["/works/*[1]::title", "nosuch://h/x.json"]);
    assert!(!ok && out.is_empty(), "{out}");
    assert!(
        err.contains("a URL, and no source of this build opens at 'nosuch://'"),
        "{err}"
    );
    assert_eq!(
        qua(&d, &["/works/*[1]::title", "./nosuch:/h/x.json"]),
        ("Iliad".to_string(), String::new(), true)
    );
    let _ = std::fs::remove_dir_all(&d);
}
