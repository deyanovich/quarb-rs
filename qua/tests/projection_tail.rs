//! A bare projection with one node reference as the topic reads the
//! node the reference names, with a pipe tail after it as without
//! one.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-projtail-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // the root holds a property, `title`
    std::fs::write(
        dir.join("h.json"),
        r#"{"title":"Hamlet","speeches":[
            {"who":"BARNARDO","words":2},
            {"who":"FRANCISCO","words":7},
            {"who":"BARNARDO","words":4}]}"#,
    )
    .unwrap();
    dir
}

fn ok(dir: &Path, query: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args([query, "h.json"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{query}: {err}");
    assert_eq!(err, "", "{query}");
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .replace('\n', " ")
}

/// A bare projection with a node reference as the topic reads the
/// node the reference names, with a pipe tail after it as without
/// one. (With a tail it read the node the thread stood at: in an
/// aggregate body after `@@_ | ...` every thread read the first's.)
#[test]
fn a_projection_with_a_tail_reads_the_topics_node() {
    let d = fixture("tail");
    assert_eq!(
        ok(
            &d,
            "/speeches/*[1] | .m | ^/speeches/*[2] | $.m | %(a = ::who; b = (::who | lower); c = (::words | $_ + 1))"
        ),
        "%(a = \"BARNARDO\"; b = \"barnardo\"; c = 3)"
    );
    assert_eq!(
        ok(
            &d,
            "/speeches/* | .s@(@@_ | ... | [::who = \"BARNARDO\"] | (::words | $_ * 10)) | $.s @| first"
        ),
        "@(20; 40)"
    );
}
