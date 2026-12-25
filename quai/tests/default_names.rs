//! A session started over several sources names a source with no
//! name as its own mount line does: the file's stem, the readings in
//! front and the options set aside (spec: Mounting; Mount Strings,
//! "one text means one thing wherever it is written").
//!
//! The command line took every word before a colon for a scheme and
//! refused it ("a scheme target in a mount needs an explicit name"),
//! where `mount text:proem.txt` in the session mounted `/proem`; and
//! the options entered the name, `/t.csv?null=N` (the review of
//! 2026-12-17, frontends B6).
use std::io::Write;
use std::process::{Command, Stdio};

fn dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("quai-default-names-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("works.json"), r#"{"works":[{"title":"Iliad"}]}"#).unwrap();
    std::fs::write(
        dir.join("proem.txt"),
        "Sing, goddess, the wrath of Achilles.\n\nMany a brave soul did it send to Hades.\n",
    )
    .unwrap();
    std::fs::write(dir.join("t.csv"), "title,lines\nIliad,N.A\n").unwrap();
    dir
}

/// A session fed its lines: standard output and standard error, each
/// folded to one line, and whether it ended well.
fn quai(dir: &std::path::Path, args: &[&str], lines: &str) -> (String, String, bool) {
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
    (fold(&out.stdout), fold(&out.stderr), out.status.success())
}

#[test]
fn the_command_line_names_a_source_as_the_mount_line_does() {
    let d = dir("line");
    let (out, err, ok) = quai(&d, &["works.json", "text:proem.txt"], "/*\n");
    assert!(ok, "{err}");
    assert!(out.ends_with("/works /proem"), "{out}");
    assert_eq!(err, "");
    let (out, err, ok) = quai(&d, &["works.json", "t.csv?null=N.A"], "/*\n");
    assert!(ok, "{err}");
    assert!(out.ends_with("/works /t"), "{out}");
    assert_eq!(err, "");
    let _ = std::fs::remove_dir_all(&d);
}
