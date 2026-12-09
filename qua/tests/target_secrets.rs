//! A target that carries a user and a password is not printed back
//! as written (lang's finding S26 of 2026-12-04, on the released
//! 0.77.0; the user's word: it is mended in 0.78, with no release
//! between). The errors that quote a mount's target mask the
//! password, in a URL and in the keyword form of a PostgreSQL
//! connection, and the kaiv export's header declares a store without
//! its userinfo and its options (held by the export's unit test,
//! `the_exports_header_declares_sources_without_credentials`, and by
//! `quarb::target_source`'s own).

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-secrets-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("shelf.json"), r#"{"books": [{"title": "Faust"}]}"#).unwrap();
    dir
}

/// `qua` over a query and the mount strings given: standard output
/// and standard error, each trimmed, and whether the run succeeded.
fn qua_over(dir: &Path, query: &str, mounts: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(["--reproducible", query])
        .args(mounts)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

/// An error quotes a target with its password masked.
#[test]
fn a_target_with_credentials_is_not_printed_back() {
    let d = fixture("secrets");
    // a name taken, the second source a PostgreSQL keyword target
    let (_, err, ok) = qua_over(
        &d,
        "/s",
        &[
            "s=shelf.json",
            "s=host=db user=ada password=s3cret dbname=app",
        ],
    );
    assert!(!ok);
    assert!(err.contains("password=***"), "{err}");
    assert!(!err.contains("s3cret"), "{err}");
    // a mount string refused, whose remedy writes the target again
    let (_, err, ok) = qua_over(&d, "/s", &["s=json:neo4j://ada:s3cret@localhost/neo4j"]);
    assert!(!ok);
    assert!(err.contains("neo4j://ada:***@localhost/neo4j"), "{err}");
    assert!(!err.contains("s3cret"), "{err}");
    let _ = std::fs::remove_dir_all(&d);
}
