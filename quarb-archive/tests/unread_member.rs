//! READING for a member whose content cannot be read (the user's
//! ruling of 2026-12-21, lang's L28): a member of a zip that is
//! encrypted, or packed in a way the reader does not unpack, is in
//! the listing, and its value is null. The run says so with the
//! member and the reason, once a member. Opened under its notation
//! by the composing layer, it answers as a node with no children and
//! is told of as a file that could not be opened is. Both were
//! silent: the value printed `null`, and a path into the member read
//! as an empty answer.

use quarb::ArborAdapter;
use quarb_archive::ArchiveAdapter;
use quarb_compose::ComposeAdapter;
use std::io::Write as _;

const ILIAD: &str = "Sing, O goddess, the anger of Achilles son of Peleus.\n";
const ODYSSEY: &str = "Tell me, O muse, of that ingenious hero.\n";
const NOTES: &str = r#"{"keeper": "Aristarchus"}"#;

const ENCRYPTED: &str = "it is encrypted, and this reader takes no password";

/// A run's answer and what it was told beside it, as a host tells
/// it: what waits from the reads outside a run, then the run's own.
fn told(query: &str, adapter: &impl ArborAdapter) -> (Vec<String>, Vec<String>) {
    let (result, diagnostics) =
        quarb::run_told_with_defs(query, &quarb::Defs::default(), adapter).unwrap();
    let values = match result {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|n| format!("node {}", n.0)).collect(),
    };
    let lines = quarb::take_at_mount()
        .iter()
        .chain(diagnostics.iter())
        .map(|d| d.line())
        .collect();
    (values, lines)
}

/// What waits from the reads made outside a run.
fn waiting() -> Vec<String> {
    quarb::take_at_mount().iter().map(|d| d.line()).collect()
}

/// READING's line of a member's value.
fn value_line(member: &str, reason: &str) -> String {
    format!(
        "warning READING (/{member}): '/{member}' could not be read: {reason}; its value is \
         null. Repair or unpack it: qua man READING"
    )
}

/// READING's line of a member opened under a notation.
fn opened_line(member: &str, notation: &str, reason: &str) -> String {
    format!(
        "warning READING (/{member}): '/{member}' could not be read as {notation}: {reason}; \
         it answers as a node with no children. Repair or unpack it: qua man READING"
    )
}

fn top(a: &impl ArborAdapter, name: &str) -> quarb::NodeId {
    a.children(a.root())
        .into_iter()
        .find(|&n| a.name(n).as_deref() == Some(name))
        .unwrap()
}

/// A zip of stored members, the marked ones encrypted (ZipCrypto,
/// the one encryption the library writes).
fn zip_of(members: &[(&str, &[u8], bool)]) -> Vec<u8> {
    use zip::unstable::write::FileOptionsExt as _;
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        for (name, bytes, encrypted) in members {
            let o = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            let o = if *encrypted {
                o.with_deprecated_encryption(b"Peleus")
            } else {
                o
            };
            z.start_file(*name, o).unwrap();
            z.write_all(bytes).unwrap();
        }
        z.finish().unwrap();
    }
    buf.into_inner()
}

#[test]
fn an_encrypted_member_answers_null_and_is_told_of() {
    let bytes = zip_of(&[
        ("iliad.txt", ILIAD.as_bytes(), true),
        ("odyssey.txt", ODYSSEY.as_bytes(), false),
        ("notes.json", NOTES.as_bytes(), true),
    ]);
    let a = ArchiveAdapter::from_zip_bytes(&bytes).unwrap();
    let _ = quarb::take_at_mount();
    let iliad = top(&a, "iliad.txt");
    // the reason, for a layer that tells of the member itself; the
    // reads that are no value's stay silent
    assert_eq!(a.member_unread(iliad).as_deref(), Some(ENCRYPTED));
    assert_eq!(a.member_unread(top(&a, "odyssey.txt")), None);
    assert_eq!(a.member_bytes(iliad), None);
    assert_eq!(
        a.files(),
        [("odyssey.txt".to_string(), ODYSSEY.to_string())]
    );
    assert_eq!(a.undecoded(), ["iliad.txt", "notes.json"]);
    assert_eq!(a.metadata(iliad, "encoding"), None);
    assert_eq!(waiting(), [] as [&str; 0]);
    // outside a run (a host that reads the value to print it) the
    // warning waits with what the mounts raised, once
    assert_eq!(a.default_value(iliad), None);
    assert_eq!(a.default_value(iliad), None);
    assert_eq!(waiting(), [value_line("iliad.txt", ENCRYPTED)]);
    // in a run it is the run's own, once however often the value is
    // read
    let (values, lines) = told("/iliad.txt::", &a);
    assert_eq!(values, ["null"]);
    assert_eq!(lines, [value_line("iliad.txt", ENCRYPTED)]);
    let (values, lines) = told("/iliad.txt | %(a = ::; b = ::)", &a);
    assert_eq!(values, ["%(a = null; b = null)"]);
    assert_eq!(lines, [value_line("iliad.txt", ENCRYPTED)]);
    // each member is told of, and the one that reads is not
    let (values, lines) = told("/* | %(:name; v = ::)", &a);
    assert_eq!(
        values,
        [
            r#"%(name = "iliad.txt"; v = null)"#,
            "%(name = \"odyssey.txt\"; v = \"Tell me, O muse, of that ingenious hero.\n\")",
            r#"%(name = "notes.json"; v = null)"#,
        ]
    );
    assert_eq!(
        lines,
        [
            value_line("iliad.txt", ENCRYPTED),
            value_line("notes.json", ENCRYPTED)
        ]
    );
    // what the member table answers needs no read, and says nothing
    let (values, lines) = told("/iliad.txt:::size", &a);
    assert_eq!(values, ["54_B"]);
    assert_eq!(lines, [] as [&str; 0]);
    // an archive mounted plain opens no member
    let (values, lines) = told("/notes.json/keeper::", &a);
    assert_eq!(values, [] as [&str; 0]);
    assert_eq!(lines, [] as [&str; 0]);
}

/// A stored member whose method is rewritten, in its local header
/// and in the central one, to a method the reader does not know (98,
/// PPMd).
fn zip_of_an_unknown_method() -> Vec<u8> {
    let mut bytes = zip_of(&[
        ("iliad.txt", ILIAD.as_bytes(), false),
        ("odyssey.txt", ODYSSEY.as_bytes(), false),
    ]);
    // local header: signature 4, version 2, flags 2, method 2
    assert_eq!(&bytes[..4], b"PK\x03\x04");
    bytes[8..10].copy_from_slice(&98u16.to_le_bytes());
    // central header: signature 4, made by 2, version 2, flags 2,
    // method 2
    let central = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    bytes[central + 10..central + 12].copy_from_slice(&98u16.to_le_bytes());
    bytes
}

/// `tests/fixtures/python-lzma.zip` holds `iliad.txt` under LZMA as
/// Python's `zipfile` writes it and `odyssey.txt` stored, written
/// once by Python 3.14 (`python3 -I`):
///
/// ```python
/// import zipfile
/// with zipfile.ZipFile("python-lzma.zip", "w") as z:
///     for name, method, text in [
///         ("iliad.txt", zipfile.ZIP_LZMA,
///          "Sing, O goddess, the anger of Achilles son of Peleus, "
///          "that brought countless ills upon the Achaeans.\n"),
///         ("odyssey.txt", zipfile.ZIP_STORED,
///          "Tell me, O muse, of that ingenious hero who travelled "
///          "far and wide.\n"),
///     ]:
///         info = zipfile.ZipInfo(name, date_time=(1980, 1, 1, 0, 0, 0))
///         info.compress_type = method
///         info.external_attr = 0o644 << 16
///         z.writestr(info, text)
/// ```
#[test]
fn a_member_packed_as_the_reader_does_not_unpack_is_told_of() {
    // a method the reader does not know: told by its name, with the
    // packings that are unpacked (the list is the build's: another
    // crate of a workspace build may turn one more on in the zip
    // library, so the middle of it is not held here)
    let a = ArchiveAdapter::from_zip_bytes(&zip_of_an_unknown_method()).unwrap();
    let _ = quarb::take_at_mount();
    let method = a.member_unread(top(&a, "iliad.txt")).unwrap();
    assert!(
        method.starts_with(
            "it is packed with PPMd, which this reader does not unpack; it unpacks deflate, \
             deflate64, bzip2"
        ) && method.ends_with(", LZMA and members stored as they are"),
        "{method}"
    );
    let (values, lines) = told("/iliad.txt::", &a);
    assert_eq!(values, ["null"]);
    assert_eq!(lines, [value_line("iliad.txt", &method)]);
    let (values, lines) = told("/odyssey.txt::", &a);
    assert_eq!(values, ["\"Tell me, O muse, of that ingenious hero.\n\""]);
    assert_eq!(lines, [] as [&str; 0]);

    // A member under LZMA as Python's `zipfile` writes it unpacks:
    // the reader takes the stream from the member's own head, where
    // the zip library read the head as a `.lzma` file's and every
    // such member failed in its stream, "LZ distance 3899735 is
    // beyond output size 0" (lang's use of the fourth working pin,
    // 2026-12-23).
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/python-lzma.zip");
    let a = ArchiveAdapter::open(&path).unwrap();
    assert_eq!(a.member_unread(top(&a, "iliad.txt")), None);
    let (values, lines) = told("/* | %(:name; v = ::)", &a);
    assert_eq!(
        values,
        [
            "%(name = \"iliad.txt\"; v = \"Sing, O goddess, the anger of Achilles son of \
             Peleus, that brought countless ills upon the Achaeans.\n\")",
            "%(name = \"odyssey.txt\"; v = \"Tell me, O muse, of that ingenious hero who \
             travelled far and wide.\n\")",
        ]
    );
    assert_eq!(lines, [] as [&str; 0]);

    // The same member with its stream damaged: the reader's words of
    // the stream, and not the library's debug print of them. The
    // packed bytes follow the member's name in its local header, and
    // one of them is turned over past the stream's own head.
    let mut bytes = std::fs::read(&path).unwrap();
    let name = bytes.windows(9).position(|w| w == b"iliad.txt").unwrap();
    let stream = name + 9;
    bytes[stream + 4 + 5 + 12] ^= 0xff;
    let a = ArchiveAdapter::from_zip_bytes(&bytes).unwrap();
    let damaged = a.member_unread(top(&a, "iliad.txt")).unwrap();
    assert!(
        damaged.starts_with("its packing could not be undone: ")
            || damaged == "its checksum does not hold: the member is damaged",
        "{damaged}"
    );
    assert!(!damaged.contains("Error("), "{damaged}");
    let (values, lines) = told("/iliad.txt::", &a);
    assert_eq!(values, ["null"]);
    assert_eq!(lines, [value_line("iliad.txt", &damaged)]);
    // the member that failed is not unpacked again: the same reason,
    // the same line, a run later
    let (values, lines) = told("/iliad.txt::", &a);
    assert_eq!(values, ["null"]);
    assert_eq!(lines, [value_line("iliad.txt", &damaged)]);
}

/// The archive under the composing layer as a host mounts it: the
/// members' bytes and the reason one cannot be read handed on.
fn composed(bytes: &[u8]) -> ComposeAdapter<ArchiveAdapter> {
    ComposeAdapter::new(ArchiveAdapter::from_zip_bytes(bytes).unwrap())
        .with_source_bytes(quarb_compose::archive_member_bytes)
        .with_source_unread(quarb_compose::archive_member_unread)
}

fn shelf() -> Vec<u8> {
    let inner = zip_of(&[("odyssey.txt", ODYSSEY.as_bytes(), false)]);
    zip_of(&[
        ("notes.json", NOTES.as_bytes(), true),
        ("open.json", NOTES.as_bytes(), false),
        ("iliad.txt", ILIAD.as_bytes(), true),
        // (a name that declares no notation, and one no reader takes)
        ("scroll", ILIAD.as_bytes(), true),
        ("seal.bin", &[0xff, 0xfe, 0x00, 0x01], true),
        ("inner.zip", &inner, true),
        ("fine.zip", &inner, false),
    ])
}

#[test]
fn a_member_that_cannot_be_opened_under_its_notation_is_told_of() {
    let bytes = shelf();
    let _ = quarb::take_at_mount();
    // a path into the member: no children, and the notation it was
    // to be read as beside the reason
    let (values, lines) = told("/notes.json/keeper::", &composed(&bytes));
    assert_eq!(values, [] as [&str; 0]);
    assert_eq!(lines, [opened_line("notes.json", "json", ENCRYPTED)]);
    let (values, lines) = told("/iliad.txt/* @| count", &composed(&bytes));
    assert_eq!(values, ["0"]);
    assert_eq!(lines, [opened_line("iliad.txt", "text", ENCRYPTED)]);
    // an archive in the archive whose bytes cannot be read
    let (values, lines) = told("/inner.zip/* @| count", &composed(&bytes));
    assert_eq!(values, ["0"]);
    assert_eq!(lines, [opened_line("inner.zip", "archive", ENCRYPTED)]);
    // the value keeps its own words under the layer
    let (values, lines) = told("/notes.json::", &composed(&bytes));
    assert_eq!(values, ["null"]);
    assert_eq!(lines, [value_line("notes.json", ENCRYPTED)]);
    // a walk that enters every member says each once
    let (values, lines) = told("//keeper::", &composed(&bytes));
    assert_eq!(values, [r#""Aristarchus""#]);
    assert_eq!(
        lines,
        [
            opened_line("notes.json", "json", ENCRYPTED),
            opened_line("iliad.txt", "text", ENCRYPTED),
            opened_line("inner.zip", "archive", ENCRYPTED),
        ]
    );
    // a member whose notation nothing declares is not opened, and
    // the members that read are not told of
    for (query, answer) in [
        ("/scroll/* @| count", "0"),
        ("/seal.bin/* @| count", "0"),
        ("/open.json/keeper::", r#""Aristarchus""#),
        (
            "/fine.zip/odyssey.txt::",
            "\"Tell me, O muse, of that ingenious hero.\n\"",
        ),
    ] {
        let (values, lines) = told(query, &composed(&bytes));
        assert_eq!(values, [answer], "{query}");
        assert_eq!(lines, [] as [&str; 0], "{query}");
    }
}

/// One member, one READING in a run, whichever read came first, and
/// the opening's line is the one told: the value's line is not
/// raised where the opening's waits, and is taken back where the
/// value was asked first.
#[test]
fn a_member_read_both_ways_is_told_of_once() {
    let bytes = shelf();
    let _ = quarb::take_at_mount();
    let (values, lines) = told("/notes.json | %(v = ::; k = /keeper::)", &composed(&bytes));
    assert_eq!(values, ["%(v = null; k = null)"]);
    assert_eq!(lines, [opened_line("notes.json", "json", ENCRYPTED)]);
    let (values, lines) = told("/notes.json | %(k = /keeper::; v = ::)", &composed(&bytes));
    assert_eq!(values, ["%(k = null; v = null)"]);
    assert_eq!(lines, [opened_line("notes.json", "json", ENCRYPTED)]);
    // while the mount stands the opening is told once, the probe
    // being remembered; the value is told of in every run that asks
    // it
    let a = composed(&bytes);
    let (_, lines) = told("/notes.json/keeper::", &a);
    assert_eq!(lines, [opened_line("notes.json", "json", ENCRYPTED)]);
    let (_, lines) = told("/notes.json/keeper::", &a);
    assert_eq!(lines, [] as [&str; 0]);
    let (_, lines) = told("/notes.json::", &a);
    assert_eq!(lines, [value_line("notes.json", ENCRYPTED)]);
    let (_, lines) = told("/notes.json::", &a);
    assert_eq!(lines, [value_line("notes.json", ENCRYPTED)]);
}

/// Outside a run, the value first: the opening that follows takes
/// the value's line back and tells its own, one line of the member.
#[test]
fn a_member_read_both_ways_outside_a_run_is_told_of_once() {
    let bytes = shelf();
    let _ = quarb::take_at_mount();
    let a = composed(&bytes);
    let notes = top(&a, "notes.json");
    assert_eq!(a.default_value(notes), None);
    assert!(a.children(notes).is_empty());
    assert_eq!(waiting(), [opened_line("notes.json", "json", ENCRYPTED)]);
    // and the opening first
    let a = composed(&bytes);
    let iliad = top(&a, "iliad.txt");
    assert!(a.children(iliad).is_empty());
    assert_eq!(a.default_value(iliad), None);
    assert_eq!(waiting(), [opened_line("iliad.txt", "text", ENCRYPTED)]);
}

/// A symbolic link that leads to nothing in the archive is told of
/// where it is opened under its notation, in the words a directory's
/// link to nothing has. Its value is null with nothing said, as a
/// directory's is.
#[test]
fn a_link_that_leads_out_of_the_archive_is_told_of_when_opened() {
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut cursor);
        let o = zip::write::SimpleFileOptions::default().unix_permissions(0o777);
        z.add_symlink("gone.json", "../outside.json", o).unwrap();
        z.start_file("open.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(NOTES.as_bytes()).unwrap();
        z.finish().unwrap();
    }
    let bytes = cursor.into_inner();
    let _ = quarb::take_at_mount();
    let (values, lines) = told("/gone.json/keeper::", &composed(&bytes));
    assert_eq!(values, [] as [&str; 0]);
    assert_eq!(
        lines,
        [
            "warning READING (/gone.json): '/gone.json' is a symbolic link to nothing (it points \
          at '../outside.json'); it answers as a node with no children. Repair or unpack it: qua \
          man READING"
        ]
    );
    let (values, lines) = told("/gone.json::", &composed(&bytes));
    assert_eq!(values, ["null"]);
    assert_eq!(
        lines,
        [
            "warning READING (/gone.json): '/gone.json' is a symbolic link to nothing (it points \
             at '../outside.json'); its value is null. Repair or unpack it: qua man READING"
        ]
    );
}

/// The members of a 7z block under a password are listed from the
/// headers and not read: each has the value null and READING names it
/// (the user's ruling of 2026-12-21, lang's L28). The archive is read
/// a block at a time, and the whole mount was refused at such a
/// block. The file holds two members, `catalogue.md` and
/// `notes.json`, and was written by py7zr under a password with the
/// names plain (`py7zr.SevenZipFile(path, "w", password=…,
/// header_encryption=False)`).
#[test]
fn the_members_of_a_7z_block_under_a_password_are_listed_and_told_of() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/locked.7z");
    let a = ArchiveAdapter::open(&path).unwrap();
    let _ = quarb::take_at_mount();
    let (values, lines) = told("//* | %(:path; :::size; v = ::)", &a);
    assert_eq!(
        values,
        [
            r#"%(path = "/catalogue.md"; size = 12_B; v = null)"#,
            r#"%(path = "/notes.json"; size = 26_B; v = null)"#
        ]
    );
    assert_eq!(
        lines,
        [
            value_line("catalogue.md", ENCRYPTED),
            value_line("notes.json", ENCRYPTED)
        ]
    );
}
