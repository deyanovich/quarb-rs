//! A session prints no secret of a target: at its start, in a mount
//! line's refusal, in a warning. (The review of 2026-12-17, graph B3
//! and front ends B2: `quai 'host=… password=…'` printed the
//! password as the runtime laid the error out, and a `mount` line
//! that was refused quoted its target as written, a `?password=`
//! read again with it.)

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The made-up secret of these runs. It is in nothing `quai` prints.
const S: &str = "MadeUp7x";

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quai-secrets-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("shelf.json"), r#"{"books": [{"title": "Faust"}]}"#).unwrap();
    std::fs::write(
        dir.join("authors.json"),
        r#"{"authors": [{"name": "Goethe"}]}"#,
    )
    .unwrap();
    dir
}

/// `quai` over `args`, fed `lines`: both streams together.
fn quai(dir: &Path, args: &[&str], lines: &str) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_quai"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("QUARB_LOCALE", "C")
        .env("QUARB_OFFLINE", "localhost")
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
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// A source that no opener takes ends the session before its first
/// line, and the error names it with no password.
#[test]
fn the_start_prints_no_password() {
    let d = fixture("start");
    for target in [
        format!("host=127.0.0.1 port=1 password={S} dbname=x"),
        format!("user=virgil password={S} host=127.0.0.1"),
        format!("http://virgil:{S}@127.0.0.1:1/x.json"),
        format!("azz://127.0.0.1:1/c?sig={S}"),
        format!("shelf.json?token={S}"),
        format!("a--b=neo4j://virgil:{S}@127.0.0.1:1/db"),
    ] {
        let said = quai(&d, &[&target], "/x\n");
        assert!(!said.contains(S), "{target}\n{said}");
        assert!(!said.trim().is_empty(), "{target}: nothing is told");
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// A mount line that is refused, or that warns, quotes its target
/// with what is secret in it masked.
#[test]
fn a_mount_line_prints_no_secret() {
    let d = fixture("line");
    let lines = format!(
        "mount neo4j://virgil:{S}@127.0.0.1:1/app\n\
         mount mongodb://virgil:{S}@127.0.0.1:1/\n\
         mount ?password={S}\n\
         mount ?token={S}\n\
         mount nosuch=?password={S}\n\
         mount d=shelf.json?password={S}\n\
         mount e=shelf.json?kee={S}\n\
         mount f=http://virgil:{S}@127.0.0.1:1/x.json\n\
         mount a=neo4j://virgil:Zq#{S}@127.0.0.1:1/app\n\
         mount a--b=neo4j://virgil:{S}@127.0.0.1:1/app\n\
         /a/books/1::title\n"
    );
    let said = quai(&d, &["a=shelf.json", "b=authors.json"], &lines);
    assert!(!said.contains(S), "{said}");
    assert!(!said.contains("Zq"), "{said}");
    // the refusals are told, each with its mask where it quotes one
    assert!(
        said.contains("neo4j://virgil:***@127.0.0.1:1/app"),
        "{said}"
    );
    assert!(said.contains("?password=***"), "{said}");
    assert!(said.contains("?token=***"), "{said}");
    let _ = std::fs::remove_dir_all(&d);
}
