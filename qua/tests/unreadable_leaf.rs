//! READING, the warning (the user's ruling of 2026-12-01): a path
//! entered a file of a mount that grafts its documents, the file is
//! in the listing and its notation is declared (by its name here),
//! and it could not be read or parsed. It answers as a node with no
//! children, as it did, and the run says so with the file, the
//! notation and the reason, once a file. It was silent: a path into a
//! broken file read as an empty answer. A file whose notation nothing
//! declares is not read, a name the directory does not hold is a missing
//! node, and of neither is anything said.

use std::path::{Path, PathBuf};

fn dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "quarb-unreadable-leaf-{}-{tag}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("docs")).unwrap();
    std::fs::write(dir.join("docs/good.json"), r#"{"items": [{"k": "a"}]}"#).unwrap();
    std::fs::write(dir.join("docs/broken.json"), "not json {{{").unwrap();
    std::fs::write(dir.join("docs/broken.yaml"), "a: [1, 2\n").unwrap();
    std::fs::write(dir.join("docs/image.png"), b"\x89PNG\r\n").unwrap();
    std::fs::write(dir.join("docs/notes.txt"), "plain words\n").unwrap();
    dir
}

fn run(dir: &Path, args: &[&str]) -> (String, Vec<String>) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr)
            .lines()
            .map(String::from)
            .collect(),
    )
}

#[test]
fn a_file_that_does_not_parse_is_told_of() {
    let d = dir("parse");
    let (out, err) = run(&d, &["/broken.json/* @| count", "docs?graft"]);
    assert_eq!(out, "0");
    assert_eq!(err.len(), 1, "{err:?}");
    // the file is named under the target as the mount wrote it, not
    // by the absolute path it is opened by (a transcript carried the
    // machine's own directories)
    assert_eq!(
        err[0],
        "warning READING (/broken.json): 'docs/broken.json' could not be read as json: \
         expected ident at line 1 column 2; it answers as a node with no children. Mount it \
         alone: qua man READING"
    );
    // (an absolute target is written absolute, and so printed)
    let whole = format!("{}?graft", d.join("docs").display());
    let (_, abs) = run(&d, &["/broken.json/* @| count", &whole]);
    assert!(
        abs[0].contains(&format!("'{}' could", d.join("docs/broken.json").display())),
        "{}",
        abs[0]
    );
    // a walk that enters every file says each once, with its own
    // notation and reason
    let (out, err) = run(&d, &["//k @| count", "docs?graft"]);
    assert_eq!(out, "1");
    assert_eq!(err.len(), 2, "{err:?}");
    assert!(err[0].contains("(/broken.json)") && err[0].contains("read as json"));
    assert!(err[1].contains("(/broken.yaml)") && err[1].contains("read as yaml"));
    // under the command line's switch as under the mount string's
    let (_, flagged) = run(&d, &["--graft", "//k @| count", "docs"]);
    assert_eq!(flagged, err);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn what_is_not_read_is_not_told_of() {
    let d = dir("silent");
    for query in [
        // a file that reads
        "/good.json/items/* @| count",
        // a name the directory does not hold: a missing node
        "/nosuch.json/x @| count",
        // a file whose notation nothing declares; plain text reads
        "/image.png/* @| count",
        "/notes.txt @| count",
    ] {
        let (_, err) = run(&d, &[query, "docs?graft"]);
        assert!(err.is_empty(), "{query}: {err:?}");
    }
    // a directory mounted plain opens no file
    let (out, err) = run(&d, &["/broken.json/* @| count", "docs"]);
    assert_eq!(out, "0");
    assert!(err.is_empty(), "{err:?}");
    let _ = std::fs::remove_dir_all(&d);
}

#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_opened_is_told_of() {
    use std::os::unix::fs::PermissionsExt;
    let d = dir("locked");
    let locked = d.join("docs/locked.json");
    std::fs::write(&locked, r#"{"n": 3}"#).unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    // (a run as root reads it all the same: nothing to hold then)
    if std::fs::read(&locked).is_ok() {
        return;
    }
    let (out, err) = run(&d, &["/locked.json/* @| count", "docs?graft"]);
    assert_eq!(out, "0");
    assert_eq!(err.len(), 1, "{err:?}");
    assert!(
        err[0].starts_with("warning READING (/locked.json): '")
            && err[0].contains("could not be read as json: Permission denied"),
        "{}",
        err[0]
    );
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).unwrap();
    let _ = std::fs::remove_dir_all(&d);
}

/// A symbolic link to nothing is told of in its own words (the user's
/// ruling of 2026-12-02): the listing shows the name, and the system's
/// "No such file or directory" of it read as a contradiction. The
/// message names what the link points at, as the link holds it. A link
/// that loops keeps the system's words, and a link to a file that is
/// there is that file.
#[cfg(unix)]
#[test]
fn a_symbolic_link_to_nothing_is_told_of_in_its_own_words() {
    use std::os::unix::fs::symlink;
    let d = dir("link");
    symlink("../old/gone.json", d.join("docs/gone.json")).unwrap();
    symlink("gone.json", d.join("docs/chain.json")).unwrap();
    symlink("loop.json", d.join("docs/loop.json")).unwrap();
    symlink("good.json", d.join("docs/fine.json")).unwrap();
    let (out, err) = run(&d, &["/gone.json/* @| count", "docs?graft"]);
    assert_eq!(out, "0");
    assert_eq!(
        err,
        [
            "warning READING (/gone.json): 'docs/gone.json' is a symbolic link to nothing (it \
             points at '../old/gone.json'); it answers as a node with no children. Mount it \
             alone: qua man READING"
        ]
    );
    // a chain of links that ends nowhere: the link's own first step
    let (_, err) = run(&d, &["/chain.json/* @| count", "docs?graft"]);
    assert_eq!(err.len(), 1, "{err:?}");
    assert!(
        err[0]
            .contains("'docs/chain.json' is a symbolic link to nothing (it points at 'gone.json')"),
        "{}",
        err[0]
    );
    // a loop is another failure, in the system's words
    let (_, err) = run(&d, &["/loop.json/* @| count", "docs?graft"]);
    assert_eq!(err.len(), 1, "{err:?}");
    assert!(
        err[0].starts_with(
            "warning READING (/loop.json): 'docs/loop.json' could not be read as json: "
        ),
        "{}",
        err[0]
    );
    // a link to a file that is there reads as the file
    let (out, err) = run(&d, &["/fine.json/items/* @| count", "docs?graft"]);
    assert_eq!(out, "1");
    assert!(err.is_empty(), "{err:?}");
    // a directory mounted plain opens no file, and says nothing of a link
    let (_, err) = run(&d, &["/gone.json/* @| count", "docs"]);
    assert!(err.is_empty(), "{err:?}");
    let _ = std::fs::remove_dir_all(&d);
}

/// A table's cell is no file: a column that declares its notation
/// holds a cell that is not written in it, the cell stays a leaf, and
/// nothing is said, under the plan that reads the rows as under the
/// plan that hands the predicate to the database (which reads no cell
/// here: the first build told of the cell on the one plan and not on
/// the other).
#[test]
fn a_cell_of_a_column_is_not_told_of() {
    let d = dir("cell");
    let db = d.join("rows.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TABLE jrows (id INTEGER PRIMARY KEY, j JSON);
         INSERT INTO jrows VALUES (1, '{\"tag\": \"gold\"}'), (2, 'not json'),
           (3, '{\"tag\": \"plain\"}');",
    )
    .unwrap();
    drop(conn);
    let query = r#"/jrows/*[/j/tag:: = "gold"]::id"#;
    let (pushed, err) = run(&d, &[query, "rows.db"]);
    assert_eq!(pushed, "1");
    assert!(err.is_empty(), "{err:?}");
    let (scanned, err) = run(&d, &["--no-pushdown", query, "rows.db"]);
    assert_eq!(scanned, "1");
    assert!(err.is_empty(), "{err:?}");
    let _ = std::fs::remove_dir_all(&d);
}
