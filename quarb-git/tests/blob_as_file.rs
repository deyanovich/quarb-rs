//! A blob of a git mount reads as a file of a directory does (the
//! user's ruling of 2026-12-22, IM109, "(a)": "One surface here too:
//! a blob bears the traits of its name as a file does and opens under
//! `--graft`").

use quarb_git::GitAdapter;
use std::path::{Path, PathBuf};
use std::process::Command;

fn sh(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .env("GIT_AUTHOR_NAME", "Ada")
        .env("GIT_AUTHOR_EMAIL", "ada@example.org")
        .env("GIT_COMMITTER_NAME", "Ada")
        .env("GIT_COMMITTER_EMAIL", "ada@example.org")
        .env("GIT_AUTHOR_DATE", "2020-01-01T00:00:00Z")
        .env("GIT_COMMITTER_DATE", "2020-01-01T00:00:00Z")
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

const ILIAD: &str = "Sing, O goddess, the anger of Achilles\n";

/// The east room as a repository of two commits. The first, tagged
/// `start`, holds every file; the second changes the notes and
/// nothing else.
fn east_room(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-git-test-{tag}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("epic")).unwrap();
    std::fs::create_dir_all(dir.join(".shelf")).unwrap();
    sh(&dir, &["init", "-q", "-b", "master"]);
    let files: [(&str, &[u8]); 9] = [
        ("iliad.txt", ILIAD.as_bytes()),
        ("notes.md", b"# The east room\n\nThe catalogue of ships.\n"),
        ("data.json", br#"{"keeper": "Briseis"}"#),
        ("main.rs", b"fn main() {}\n"),
        (".hidden", b"Briseis\n"),
        // (the name alone says archive: the bytes are no text)
        ("room.tar.gz", b"\x1f\x8b\x08\x00"),
        // «café» in Latin-1: no UTF-8
        ("latin.txt", b"caf\xe9\n"),
        (
            "epic/odyssey.txt",
            b"Tell me, O muse, of that ingenious hero\n",
        ),
        (".shelf/keeper.json", br#"{"keeper": "Briseis"}"#),
    ];
    for (path, bytes) in files {
        std::fs::write(dir.join(path), bytes).unwrap();
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink("iliad.txt", dir.join("first.txt")).unwrap();
    sh(&dir, &["add", "-A"]);
    sh(&dir, &["commit", "-q", "-m", "the east room"]);
    sh(&dir, &["tag", "start"]);
    std::fs::write(
        dir.join("notes.md"),
        "# The east room\n\nThe catalogue of ships, in full.\n",
    )
    .unwrap();
    sh(&dir, &["add", "-A"]);
    sh(
        &dir,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            "160000,0123456789abcdef0123456789abcdef01234567,vendor.rs",
        ],
    );
    sh(&dir, &["commit", "-q", "-m", "the catalogue in full"]);
    dir
}

fn values(a: &GitAdapter, q: &str) -> Vec<String> {
    match quarb::run(q, a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.locator(n)).collect(),
    }
}

/// What a query answers, each value on its own.
fn answers(a: &GitAdapter, q: &str) -> Vec<String> {
    values(a, q)
}

/// A blob bears, after its kind, the class of its extension, the
/// language and the extension, and `hidden` on a dot name. Each bore
/// `blob` alone (and `changed`). A tree takes nothing from its name,
/// and a symbolic link and a submodule's entry, which the ruling
/// does not name, bear what they bore.
#[test]
fn a_blob_bears_the_traits_of_its_name() {
    let dir = east_room("traits");
    let a = GitAdapter::open(&dir).unwrap();
    for (name, traits) in [
        ("iliad.txt", "blob, text, txt"),
        ("notes.md", "blob, text, md, changed"),
        ("data.json", "blob, data, json"),
        ("main.rs", "blob, code, rust, rs"),
        (".hidden", "blob, hidden"),
        ("room.tar.gz", "blob, archive, gz, tar"),
        ("latin.txt", "blob, text, txt"),
        ("epic/odyssey.txt", "blob, text, txt"),
        (".shelf/keeper.json", "blob, data, json"),
        ("epic", "tree"),
        (".shelf", "tree"),
        ("first.txt", "blob"),
        ("vendor.rs", "blob, changed"),
    ] {
        assert_eq!(
            answers(&a, &format!("/HEAD/{name} | :traits")),
            [traits],
            "{name}"
        );
    }
    // the kind is the adapter's own word, as before
    assert_eq!(answers(&a, "/HEAD/iliad.txt | :kind"), ["blob"]);
    // in the commit that the tag names every entry is in the diff
    assert_eq!(
        answers(&a, "/tags/start/main.rs | :traits"),
        ["blob, code, rust, rs, changed"]
    );
}

/// A step selects blobs by class, by language, by ending and by
/// `hidden`, as it selects the files of a directory. Each of these
/// selected nothing in a repository.
#[test]
fn a_step_selects_blobs_as_it_selects_files() {
    let dir = east_room("select");
    let a = GitAdapter::open(&dir).unwrap();
    for (q, names) in [
        (
            "/HEAD//*<text> | :name",
            &["odyssey.txt", "iliad.txt", "latin.txt", "notes.md"][..],
        ),
        (
            "/HEAD//*<txt> | :name",
            &["odyssey.txt", "iliad.txt", "latin.txt"],
        ),
        ("/HEAD//*<md> | :name", &["notes.md"]),
        ("/HEAD//*<data> | :name", &["keeper.json", "data.json"]),
        ("/HEAD//*<json> | :name", &["keeper.json", "data.json"]),
        ("/HEAD//*<code> | :name", &["main.rs"]),
        ("/HEAD//*<rust> | :name", &["main.rs"]),
        ("/HEAD//*<archive> | :name", &["room.tar.gz"]),
        ("/HEAD//*<tar> | :name", &["room.tar.gz"]),
        ("/HEAD//*<hidden> | :name", &[".hidden"]),
        ("/HEAD//*<changed> | :name", &["notes.md", "vendor.rs"]),
        ("/HEAD//*<tree> | :name", &[".shelf", "epic"]),
        // `file` is a directory's word: a blob says `blob`
        ("/HEAD//*<file> | :name", &[]),
    ] {
        assert_eq!(answers(&a, q), names, "{q}");
    }
    assert_eq!(answers(&a, "/HEAD//*<blob> @| count"), ["11"]);
}

/// What the ruling does not name stays: a blob answers the metadata
/// it answered, and a file's keys it does not have are null.
#[test]
fn a_blobs_metadata_is_as_it_was() {
    let dir = east_room("meta");
    let a = GitAdapter::open(&dir).unwrap();
    assert_eq!(
        answers(&a, "/HEAD/iliad.txt | :meta"),
        ["type, mode, hash, size"]
    );
    assert_eq!(
        answers(&a, "/HEAD/iliad.txt | %(:::size; :::type; :::mode)"),
        [r#"%(size = 39_B; type = "blob"; mode = "100644")"#]
    );
    assert_eq!(
        answers(&a, "/HEAD/iliad.txt | %(:::extension; :::is-file)"),
        ["%(extension = null; is-file = null)"]
    );
    assert_eq!(answers(&a, "/HEAD/iliad.txt::"), [ILIAD]);
}
