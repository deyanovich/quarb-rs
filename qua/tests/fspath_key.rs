//! `:::fspath`, the one key that says where a file is on the disk
//! (the user's rulings of 2026-12-07, AS112 and AS126): a node of a
//! directory mount answers its path as the mount's target wrote it,
//! `shelf/epic/iliad.txt` for a mount of `shelf`, `./epic/iliad.txt`
//! for a mount of `.`, absolute only where the target was written
//! absolute.
//!
//! Since 0.78 a node prints, and its provenance answers, its path
//! under the mount alone (rulings D19, D20 and AS110), and nothing
//! else in a query names a directory of the machine.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-fspath-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("shelf/epic")).unwrap();
    std::fs::write(
        dir.join("shelf/epic/iliad.txt"),
        "Sing, goddess, the wrath of Achilles.\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("shelf/epic/notes.json"),
        r#"{"rooms":[{"n":1},{"n":2}]}"#,
    )
    .unwrap();
    dir
}

/// Standard output's lines, with nothing on standard error.
fn qua(dir: &Path, args: &[&str]) -> Vec<String> {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .arg("--reproducible")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{args:?}: {err}");
    assert_eq!(err, "", "{args:?}");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .collect()
}

#[test]
fn a_file_answers_its_path_as_the_target_wrote_it() {
    let d = fixture("written");
    // at the apex and under a name: the target as written, then the
    // node's own path under it
    assert_eq!(
        qua(&d, &["/epic/iliad.txt:::fspath", "shelf"]),
        ["shelf/epic/iliad.txt"]
    );
    assert_eq!(
        qua(&d, &["/s/epic/iliad.txt:::fspath", "s=shelf"]),
        ["shelf/epic/iliad.txt"]
    );
    // the directory itself and a directory inside it
    assert_eq!(qua(&d, &["/s/epic:::fspath", "s=shelf"]), ["shelf/epic"]);
    assert_eq!(qua(&d, &["/s:::fspath", "s=shelf"]), ["shelf"]);
    // a mount of `.`
    assert_eq!(
        qua(&d.join("shelf"), &["/epic/iliad.txt:::fspath", "."]),
        ["./epic/iliad.txt"]
    );
    // absolute only where the target was written absolute
    let absolute = d.join("shelf");
    assert_eq!(
        qua(
            &d,
            &["/epic/iliad.txt:::fspath", &absolute.display().to_string()]
        ),
        [absolute.join("epic/iliad.txt").display().to_string()]
    );
    // and the node prints, and its provenance answers, the path under
    // the mount, as before the key
    assert_eq!(
        qua(&d, &["/s/epic/iliad.txt | %(:path; :source)", "s=shelf"]),
        [r#"%(path = "/epic/iliad.txt"; source = "s")"#]
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The key is listed among a file's metadata, and a node inside a
/// file that was grafted has none: it is a node of the document, and
/// the file is the node above it.
#[test]
fn the_key_is_the_files_and_no_inner_nodes() {
    let d = fixture("inner");
    let meta = qua(&d, &["/epic/iliad.txt:meta", "shelf"]);
    assert_eq!(meta.len(), 1, "{meta:?}");
    assert!(meta[0].contains("fspath"), "{meta:?}");
    assert_eq!(
        qua(&d, &["--graft", "/epic/notes.json:::fspath", "shelf"]),
        ["shelf/epic/notes.json"]
    );
    assert_eq!(
        qua(
            &d,
            &["--graft", "/epic/notes.json/rooms/1:::fspath", "shelf"]
        ),
        ["null"]
    );
    let _ = std::fs::remove_dir_all(&d);
}
