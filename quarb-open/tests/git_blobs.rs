//! A blob of a git mount reads as a file of a directory does (the
//! user's ruling of 2026-12-22, IM109, "(a)": "One surface here too:
//! a blob bears the traits of its name as a file does and opens under
//! `--graft`").

use quarb::QueryResult;
use quarb_open::{OpenOpts, open_mount};
use std::io::Write as _;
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

/// A zip of the files, each at its path.
fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut cursor);
        let o = zip::write::SimpleFileOptions::default();
        for (name, bytes) in files {
            z.start_file(*name, o).unwrap();
            z.write_all(bytes).unwrap();
        }
        z.finish().unwrap();
    }
    cursor.into_inner()
}

const ILIAD: &str = "Sing, O goddess, the anger of Achilles\n";

/// The east room twice: as a plain directory, and as a repository
/// with the same files in its one commit. The two targets, the
/// directory first.
fn east_room(tag: &str) -> (String, String) {
    let dir = std::env::temp_dir().join(format!("quarb-git-blobs-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let shelf = zip_of(&[("catalogue.json", br#"{"keeper": "Aristarchus"}"#)]);
    let files: [(&str, &[u8]); 9] = [
        ("iliad.txt", ILIAD.as_bytes()),
        ("notes.md", b"# The east room\n\nThe catalogue of ships.\n"),
        (
            "data.json",
            br#"{"keeper": "Briseis", "books": [{"title": "Iliad"}, {"title": "Odyssey"}]}"#,
        ),
        ("main.rs", b"fn main() {}\n"),
        (".hidden", b"Briseis\n"),
        // «Ä» in Latin-1: no UTF-8
        ("sigla.json", b"{\"siglum\": \"\xc4\"}"),
        ("broken.json", br#"{"keeper": "#),
        ("shelf.zip", shelf.as_slice()),
        (
            "epic/odyssey.txt",
            b"Tell me, O muse, of that ingenious hero\n",
        ),
    ];
    let (plain, repo): (PathBuf, PathBuf) = (dir.join("plain"), dir.join("repo"));
    for root in [&plain, &repo] {
        std::fs::create_dir_all(root.join("epic")).unwrap();
        for (path, bytes) in files {
            std::fs::write(root.join(path), bytes).unwrap();
        }
    }
    sh(&repo, &["init", "-q", "-b", "master"]);
    sh(&repo, &["add", "-A"]);
    sh(&repo, &["commit", "-q", "-m", "the east room"]);
    (
        plain.display().to_string(),
        format!("git:{}", repo.display()),
    )
}

/// What a query answers over a target as the library mounts it, and
/// what the run was told beside it.
fn told(target: &str, opts: &OpenOpts, query: &str) -> Result<(Vec<String>, Vec<String>), String> {
    let _ = quarb::take_at_mount();
    let m = open_mount(Path::new(target), opts).map_err(|e| format!("{e:#}"))?;
    let (result, diagnostics) =
        quarb::run_told_with_defs(query, &quarb::Defs::default(), &m.adapter)
            .map_err(|e| format!("{e:?}"))?;
    let values = match result {
        QueryResult::Values(vs) => vs
            .iter()
            .map(|v| match v {
                quarb::Value::Null => "null".to_string(),
                v => v.to_string(),
            })
            .collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| (m.render)(*n)).collect(),
    };
    let lines = quarb::take_at_mount()
        .iter()
        .chain(diagnostics.iter())
        .map(|d| d.line())
        .collect();
    Ok((values, lines))
}

fn opts(graft: bool) -> OpenOpts {
    OpenOpts {
        hidden: true,
        graft,
        ..OpenOpts::default()
    }
}

/// Under `--graft` a blob opens as a file of a directory does: the
/// same queries answer alike over the directory and over the
/// repository that holds the same files. The option opened nothing
/// in a repository and said nothing.
#[test]
fn under_the_option_a_blob_opens_as_a_file_does() {
    let (plain, repo) = east_room("graft");
    for (q, answer) in [
        ("/data.json/keeper::", &["Briseis"][..]),
        ("/data.json/books/*/title::", &["Iliad", "Odyssey"]),
        ("/data.json | :n-children", &["2"]),
        ("/notes.md/* | :kind", &["html"]),
        ("/iliad.txt/* | :kind", &["paragraph"]),
        ("/main.rs/* | :kind", &["function_item"]),
        // an archive stored in the tree opens from its bytes
        ("/shelf.zip/* | :name", &["catalogue.json"]),
        ("/shelf.zip/catalogue.json/keeper::", &["Aristarchus"]),
        ("//*<archive> | :name", &["shelf.zip"]),
        ("//*<hidden> | :name", &[".hidden"]),
    ] {
        let (in_dir, _) = told(&plain, &opts(true), q).unwrap();
        let (in_git, _) = told(&repo, &opts(true), &format!("/HEAD{q}")).unwrap();
        assert_eq!(in_dir, answer, "the directory: {q}");
        assert_eq!(in_git, answer, "the repository: {q}");
    }
    // a node inside a blob prints its path through the blob
    assert_eq!(
        told(&repo, &opts(true), "/HEAD/data.json/keeper")
            .unwrap()
            .0,
        ["/HEAD/data.json!/keeper"]
    );
}

/// Without the option a blob is a leaf, as a directory's file is,
/// and the notation at a step opens it, as before.
#[test]
fn without_the_option_a_blob_is_a_leaf() {
    let (_, repo) = east_room("leaf");
    assert_eq!(
        told(&repo, &opts(false), "/HEAD/data.json/keeper::")
            .unwrap()
            .0,
        Vec::<String>::new()
    );
    assert_eq!(
        told(&repo, &opts(false), "/HEAD/data.json<json>/keeper::")
            .unwrap()
            .0,
        ["Briseis"]
    );
    assert_eq!(
        told(&repo, &opts(false), "/HEAD/shelf.zip/* | :name")
            .unwrap()
            .0,
        Vec::<String>::new()
    );
}

/// A blob that the option cannot open is told of, as a file is: one
/// that does not parse, and one whose bytes are no UTF-8, which
/// reads under the mount's `?encoding=`.
#[test]
fn a_blob_that_cannot_be_opened_is_told() {
    let (_, repo) = east_room("told");
    let (answer, lines) = told(&repo, &opts(true), "/HEAD/broken.json/keeper::").unwrap();
    assert_eq!(answer, Vec::<String>::new());
    assert_eq!(
        lines,
        [
            "warning READING (/HEAD/broken.json): '/HEAD/broken.json' could not be read as \
             json: EOF while parsing a value at line 1 column 11; it answers as a node with no \
             children. Repair or unpack it: qua man READING"
        ]
    );
    let (answer, lines) = told(&repo, &opts(true), "/HEAD/sigla.json/siglum::").unwrap();
    assert_eq!(answer, Vec::<String>::new());
    assert_eq!(
        lines,
        [
            "warning READING (/HEAD/sigla.json): '/HEAD/sigla.json' could not be read as json: \
             not valid UTF-8 at byte 12 (no byte-order mark, no declaration); say its encoding \
             with ?encoding=LABEL; it answers as a node with no children. Repair or unpack it: qua \
             man READING"
        ]
    );
    let latin = format!("{repo}?encoding=latin1");
    let (answer, lines) = told(&latin, &opts(true), "/HEAD/sigla.json/siglum::").unwrap();
    assert_eq!(answer, ["\u{c4}"]);
    assert_eq!(lines, Vec::<String>::new());
}
