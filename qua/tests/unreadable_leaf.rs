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
         expected ident at line 1 column 2; it answers as a node with no children. Repair or \
         unpack it: qua man READING"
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
             points at '../old/gone.json'); it answers as a node with no children. Repair or \
             unpack it: qua man READING"
        ]
    );
    // the link's value: null, and the same warning in the value's
    // words (lang's reading of the ruling, 2026-12-23: "where a path
    // enters it and where its value is asked"). It read null with no
    // word.
    let (out, err) = run(&d, &["/gone.json::", "docs?graft"]);
    assert_eq!(out, "null");
    assert_eq!(
        err,
        [
            "warning READING (/gone.json): 'docs/gone.json' is a symbolic link to nothing (it \
             points at '../old/gone.json'); its value is null. Repair or unpack it: qua man \
             READING"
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

/// The value of a file that is there and cannot be read, for want of
/// a permission, is null, and the same warning names the file with
/// the reason (the user's ruling of 2026-12-21, lang's L28). It
/// printed `null` with nothing said, under the mount that grafts and
/// under the plain one, which opens no file and reads the value all
/// the same. One file, one line in a run, whichever read met it
/// first: its value, or the path into it.
#[cfg(unix)]
#[test]
fn a_file_whose_value_cannot_be_read_is_told_of() {
    use std::os::unix::fs::PermissionsExt;
    let d = dir("value");
    let locked = d.join("docs/locked.json");
    std::fs::write(&locked, r#"{"n": 3}"#).unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    // (a run as root reads it all the same: nothing to hold then)
    if std::fs::read(&locked).is_ok() {
        return;
    }
    let (out, err) = run(&d, &["/locked.json::", "docs"]);
    assert_eq!(out, "null");
    assert_eq!(
        err,
        [
            "warning READING (/locked.json): 'docs/locked.json' could not be read: Permission \
             denied (os error 13); its value is null. Repair or unpack it: qua man READING"
        ]
    );
    // a file that reads says nothing
    let (out, err) = run(&d, &["/notes.txt::", "docs"]);
    assert_eq!(out, "plain words");
    assert!(err.is_empty(), "{err:?}");
    // under the mount that grafts, the value as under the plain one
    let (out, err) = run(&d, &["/locked.json::", "docs?graft"]);
    assert_eq!(out, "null");
    assert_eq!(err.len(), 1, "{err:?}");
    assert!(
        err[0].starts_with("warning READING (/locked.json): 'docs/locked.json' could not be read"),
        "{}",
        err[0]
    );
    // a run that asks the value and enters the file is told once
    for query in [
        "/locked.json | %(v = ::; n = /n::)",
        "/locked.json | %(n = /n::; v = ::)",
    ] {
        let (_, err) = run(&d, &[query, "docs?graft"]);
        assert_eq!(err.len(), 1, "{query}: {err:?}");
        assert!(
            err[0].starts_with(
                "warning READING (/locked.json): 'docs/locked.json' could not be read"
            ),
            "{query}: {}",
            err[0]
        );
    }
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).unwrap();
    let _ = std::fs::remove_dir_all(&d);
}

/// A file whose content is there and cannot be read has no digest
/// (the user's ruling of 2026-12-23 on L115, "(a)"): its node digest
/// and its ancestry digest answer null, and so does the subtree
/// digest of the directory that holds it, each told under NO_DIGEST
/// beside the READING line that says why. It bore the digest of the
/// empty record, which a directory bears by right. A symbolic link
/// that leads to nothing has no content and keeps that digest. A
/// member of an archive under a password is as the file is.
#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_read_has_no_digest() {
    use std::io::Write as _;
    use std::os::unix::fs::PermissionsExt;
    use zip::unstable::write::FileOptionsExt as _;
    let d = dir("nodigest");
    std::fs::create_dir(d.join("shelf")).unwrap();
    std::fs::write(d.join("shelf/iliad.txt"), "Sing, O goddess").unwrap();
    std::os::unix::fs::symlink("nowhere.txt", d.join("shelf/lost.txt")).unwrap();
    let sealed = d.join("shelf/sealed.txt");
    std::fs::write(&sealed, "kept").unwrap();
    std::fs::set_permissions(&sealed, std::fs::Permissions::from_mode(0o000)).unwrap();
    // (a run as root reads it all the same: nothing to hold then)
    if std::fs::read(&sealed).is_ok() {
        return;
    }
    const EMPTY: &str = "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a";
    // the line of a node with no digest for its content: it names
    // READING for the reason, which the line before it says
    let no_digest = |at: &str| {
        format!(
            "warning NO_DIGEST ({at}): no digest of {at}: its content is there and could not be \
             read, as READING tells; every digest that is taken over the node answers null. \
             Leave it out: qua man NO_DIGEST"
        )
    };
    for field in ["node-digest", "ancestry-digest", "subtree-digest"] {
        let (out, err) = run(&d, &[&format!("/sealed.txt:{field}"), "shelf"]);
        assert_eq!(out, "null", "{field}");
        assert_eq!(
            err,
            [
                "warning READING (/sealed.txt): 'shelf/sealed.txt' could not be read: Permission \
                 denied (os error 13); its value is null. Repair or unpack it: qua man READING",
                &no_digest("/sealed.txt")
            ],
            "{field}"
        );
    }
    // the directory that holds it: its own record is whole, its
    // subtree is not
    let (out, err) = run(&d, &["^:subtree-digest", "shelf"]);
    assert_eq!(out, "null");
    assert_eq!(err.len(), 3, "{err:?}");
    assert!(
        err.iter()
            .any(|l| l.starts_with("warning NO_DIGEST (/sealed.txt): ")),
        "{err:?}"
    );
    let (out, err) = run(&d, &["^:node-digest", "shelf"]);
    assert_eq!(out, EMPTY);
    assert!(err.is_empty(), "{err:?}");
    // a link to nothing has no content: the empty record's digest,
    // and READING's line of the link alone
    let (out, err) = run(&d, &["/lost.txt:node-digest", "shelf"]);
    assert_eq!(out, EMPTY);
    assert_eq!(err.len(), 1, "{err:?}");
    assert!(
        err[0].starts_with("warning READING (/lost.txt): "),
        "{}",
        err[0]
    );
    // the file that reads
    let (out, err) = run(&d, &["/iliad.txt:node-digest", "shelf"]);
    assert!(out.starts_with("") && out != EMPTY, "{out}");
    assert!(err.is_empty(), "{err:?}");
    std::fs::set_permissions(&sealed, std::fs::Permissions::from_mode(0o644)).unwrap();
    // a member of an archive under a password
    {
        let mut z = zip::ZipWriter::new(std::fs::File::create(d.join("shut.zip")).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("good.txt", o).unwrap();
        z.write_all(b"Zenodotus").unwrap();
        z.start_file("notes.txt", o.with_deprecated_encryption(b"Peleus"))
            .unwrap();
        z.write_all(b"Aristarchus").unwrap();
        z.finish().unwrap();
    }
    let (out, err) = run(&d, &["/notes.txt:node-digest", "shut.zip"]);
    assert_eq!(out, "null");
    assert_eq!(
        err,
        [
            // (the archive's mount opens a member under the notation
            // its name declares, and the line is that layer's)
            "warning READING (/notes.txt): '/notes.txt' could not be read as text: it is \
             encrypted, and this reader takes no password; it answers as a node with no \
             children. Repair or unpack it: qua man READING",
            &no_digest("/notes.txt")
        ]
    );
    let (out, err) = run(&d, &["^:subtree-digest", "shut.zip"]);
    assert_eq!(out, "null");
    assert!(
        err.iter()
            .any(|l| l.starts_with("warning NO_DIGEST (/notes.txt): ")),
        "{err:?}"
    );
    let (out, err) = run(&d, &["/good.txt:node-digest", "shut.zip"]);
    assert!(out.starts_with(""), "{out}");
    assert!(err.is_empty(), "{err:?}");
    let _ = std::fs::remove_dir_all(&d);
}

/// A member of a zip that is encrypted, or packed in a way the reader
/// does not unpack, is in the listing and its content cannot be read
/// (the same ruling): its value is null, a path into it finds a node
/// with no children, and READING says which member and why. Both
/// were silent.
#[test]
fn a_member_that_cannot_be_read_is_told_of() {
    use std::io::Write as _;
    use zip::unstable::write::FileOptionsExt as _;
    let d = dir("member");
    {
        let mut z = zip::ZipWriter::new(std::fs::File::create(d.join("shut.zip")).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("good.json", o).unwrap();
        z.write_all(br#"{"keeper": "Zenodotus"}"#).unwrap();
        z.start_file("notes.json", o.with_deprecated_encryption(b"Peleus"))
            .unwrap();
        z.write_all(br#"{"keeper": "Aristarchus"}"#).unwrap();
        z.finish().unwrap();
    }
    const ENCRYPTED: &str = "it is encrypted, and this reader takes no password";
    // the value
    let (out, err) = run(&d, &["/notes.json::", "shut.zip"]);
    assert_eq!(out, "null");
    assert_eq!(
        err,
        [format!(
            "warning READING (/notes.json): '/notes.json' could not be read: {ENCRYPTED}; its \
             value is null. Repair or unpack it: qua man READING"
        )]
    );
    // a path into the member, which the archive's mount opens under
    // the notation its name declares
    let (out, err) = run(&d, &["/notes.json/* @| count", "shut.zip"]);
    assert_eq!(out, "0");
    assert_eq!(
        err,
        [format!(
            "warning READING (/notes.json): '/notes.json' could not be read as json: \
             {ENCRYPTED}; it answers as a node with no children. Repair or unpack it: qua man READING"
        )]
    );
    // the member that reads says nothing
    let (out, err) = run(&d, &["/good.json/keeper::", "shut.zip"]);
    assert_eq!(out, "Zenodotus");
    assert!(err.is_empty(), "{err:?}");
    // an archive mounted plain opens no member, and reads the value
    let (out, err) = run(&d, &["--no-graft", "/notes.json/* @| count", "shut.zip"]);
    assert_eq!(out, "0");
    assert!(err.is_empty(), "{err:?}");
    let (out, err) = run(&d, &["--no-graft", "/notes.json::", "shut.zip"]);
    assert_eq!(out, "null");
    assert_eq!(err.len(), 1, "{err:?}");
    assert!(err[0].contains(ENCRYPTED), "{}", err[0]);
    // a member under LZMA as Python's `zipfile` writes it (the
    // archive adapter's fixture, whose test says how it was made)
    let lzma = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../quarb-archive/tests/fixtures/python-lzma.zip");
    // (it unpacks: the reader takes the stream from the member's own
    // head. It read null, "its packing could not be undone: LZ
    // distance 3899735 is beyond output size 0", of a member that is
    // whole: lang's use of the fourth working pin, 2026-12-23.)
    let (out, err) = run(&d, &["/iliad.txt::", lzma.to_str().unwrap()]);
    assert_eq!(
        out,
        "Sing, O goddess, the anger of Achilles son of Peleus, that brought countless ills \
         upon the Achaeans."
    );
    assert!(err.is_empty(), "{err:?}");
    // A member under a packing the reader does not unpack is told by
    // the packing's name, with the ones that are unpacked, as a 7z's
    // is (it was "a method this reader does not unpack", which named
    // none: lang's finding of 2026-12-23). A stored member whose
    // method is rewritten to 98, PPMd, in its local header and in the
    // central one, since no tool here writes that packing into a zip.
    {
        let mut bytes = Vec::new();
        {
            let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut bytes));
            let stored = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            z.start_file("catalogue.md", stored).unwrap();
            z.write_all(b"# The catalogue\n").unwrap();
            z.finish().unwrap();
        }
        assert_eq!(&bytes[..4], b"PK\x03\x04");
        bytes[8..10].copy_from_slice(&98u16.to_le_bytes());
        let central = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        bytes[central + 10..central + 12].copy_from_slice(&98u16.to_le_bytes());
        std::fs::write(d.join("ppmd.zip"), bytes).unwrap();
    }
    let (out, err) = run(&d, &["/catalogue.md::", "ppmd.zip"]);
    assert_eq!(out, "null");
    assert_eq!(
        err,
        [
            "warning READING (/catalogue.md): '/catalogue.md' could not be read: it is packed \
             with PPMd, which this reader does not unpack; it unpacks deflate, deflate64, bzip2, \
             zstd, xz, LZMA and members stored as they are; its value is null. Repair or unpack \
             it: qua man READING"
        ]
    );
    let _ = std::fs::remove_dir_all(&d);
}
