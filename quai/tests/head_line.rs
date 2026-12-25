//! A line of a session that opens with an expression head reads no
//! source and is told nothing of the session's (the user's ruling of
//! 2026-12-22: "In quai, there is no need for a warning as the source
//! is associated with the session and not the =-query", and "In quai
//! it can read session variables $,x as well"). A path in such a line
//! is refused as on the command line.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn scratch() -> PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("quai-head-line-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("books.json"),
        r#"{"books": [{"title": "Iliad", "stock": 3}, {"title": "Odyssey", "stock": 5}]}"#,
    )
    .unwrap();
    dir
}

fn quai(dir: &Path, lines: &str) -> (String, String, bool) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_quai"))
        .arg("books.json")
        .current_dir(dir)
        .env("NO_COLOR", "1")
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
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.success(),
    )
}

#[test]
fn a_calculation_is_told_nothing_of_the_sessions_source() {
    let dir = scratch();
    let (out, err, ok) = quai(&dir, "= 1 + 1\n:quit\n");
    assert!(ok, "{err}");
    assert_eq!(err, "", "{out}");
    assert!(out.lines().any(|l| l == "2"), "{out}");
}

#[test]
fn a_calculation_reads_the_session_memory() {
    let dir = scratch();
    let (out, err, ok) = quai(
        &dir,
        "/books/*::stock @| sum | ,total\n= $,total * 2\n$,total | $_ + 1\n:quit\n",
    );
    assert!(ok, "{err}");
    assert_eq!(err, "", "{out}");
    let answers: Vec<&str> = out.lines().skip(1).collect();
    assert_eq!(answers, ["16", "9"], "{out}");
}

#[test]
fn a_path_in_a_calculation_is_refused() {
    let dir = scratch();
    let (out, err, _) = quai(
        &dir,
        "= sum(/books/*::stock)\n/books/*::stock @| sum\n:quit\n",
    );
    assert_eq!(
        err.trim(),
        "error REFUSED (query): refused: '/books/*': a query that opens with an expression \
         head, '= ...', reads no source and navigates nowhere: it has no root and no node to \
         step from. A query that navigates opens at the root, '^ | ...', or with its path",
        "{out}"
    );
    assert!(out.lines().any(|l| l == "8"), "{out}");
}
