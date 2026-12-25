//! A member of an archive reads as a file of a directory does
//! (ruled 2026-12-21, lang's L25, "(a)"): the class and the extension
//! among its traits, `:::extension`, `<hidden>` on a name that begins
//! with a dot, a symbolic link as a `<symlink>` node with its `target`
//! looked for inside the archive and nowhere else, and of its time and
//! mode what the archive stores. Three things stay an archive's own:
//! its members are opened without the option, every member is listed,
//! and a member has no pathname.

use quarb::QueryResult;
use quarb_archive::ArchiveAdapter;
use std::io::Write as _;

const POEM: &str = "Sing, O goddess, the anger of Achilles\n";

fn values(a: &ArchiveAdapter, q: &str) -> Vec<String> {
    match quarb::run(q, a).unwrap() {
        QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| a.locator(*n)).collect(),
    }
}

/// The east room as a tar: a poem under a directory, a catalogue, a
/// dot file, a link to the poem, a link to the directory, a link
/// through that link, a link that leads out of the archive, and a
/// name hard-linked to the poem.
fn east_room_tar() -> Vec<u8> {
    fn header(kind: tar::EntryType, mode: u32, size: u64) -> tar::Header {
        let mut h = tar::Header::new_gnu();
        h.set_entry_type(kind);
        h.set_mode(mode);
        h.set_size(size);
        h.set_mtime(1_700_000_000);
        h
    }
    let mut b = tar::Builder::new(Vec::new());
    let dir = &mut header(tar::EntryType::Directory, 0o755, 0);
    b.append_data(dir, "epic/", std::io::empty()).unwrap();
    for (path, data) in [
        ("epic/iliad.txt", POEM),
        ("notes.json", r#"{"keeper": "Briseis"}"#),
        (".keeper", "Briseis\n"),
        ("room.tar.gz", ""),
    ] {
        let h = &mut header(tar::EntryType::Regular, 0o640, data.len() as u64);
        b.append_data(h, path, data.as_bytes()).unwrap();
    }
    for (path, target) in [
        ("first", "epic/iliad.txt"),
        ("latest", "epic"),
        ("through", "latest/iliad.txt"),
        ("gone", "../outside.txt"),
        ("rooted", "/etc/hostname"),
    ] {
        let h = &mut header(tar::EntryType::Symlink, 0o777, 0);
        b.append_link(h, path, target).unwrap();
    }
    let h = &mut header(tar::EntryType::Link, 0o640, 0);
    b.append_link(h, "twin.txt", "epic/iliad.txt").unwrap();
    b.into_inner().unwrap()
}

/// The same room as a zip, written as a Unix tool writes one: each
/// member's mode, and its time in the Unix extra field.
fn east_room_zip() -> Vec<u8> {
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut cursor);
        let options = |mode: u32| {
            let mut o = zip::write::FileOptions::<zip::write::ExtendedFileOptions>::default()
                .unix_permissions(mode);
            // the extended timestamp: its flags (a modification time
            // follows), then the time, seconds since the epoch
            let mut field = vec![1u8];
            field.extend_from_slice(&1_700_000_000u32.to_le_bytes());
            o.add_extra_data(0x5455, field.into_boxed_slice(), false)
                .unwrap();
            o
        };
        z.add_directory("epic/", options(0o755)).unwrap();
        for (path, data) in [
            ("epic/iliad.txt", POEM),
            ("notes.json", r#"{"keeper": "Briseis"}"#),
            (".keeper", "Briseis\n"),
        ] {
            z.start_file(path, options(0o640)).unwrap();
            z.write_all(data.as_bytes()).unwrap();
        }
        for (path, target) in [
            ("first", "epic/iliad.txt"),
            ("latest", "epic"),
            ("through", "latest/iliad.txt"),
            ("gone", "../outside.txt"),
        ] {
            z.add_symlink(path, target, options(0o777)).unwrap();
        }
        z.finish().unwrap();
    }
    cursor.into_inner()
}

#[test]
fn a_member_bears_what_a_file_bears() {
    let tar = ArchiveAdapter::from_tar_bytes(&east_room_tar()).unwrap();
    let zip = ArchiveAdapter::from_zip_bytes(&east_room_zip()).unwrap();
    for (format, a) in [("tar", &tar), ("zip", &zip)] {
        let t = |q: &str| values(a, q);
        // the kind, then the class of the name and the extension
        assert_eq!(t("//iliad.txt | :traits"), ["file, text, txt"], "{format}");
        assert_eq!(t("/notes.json | :traits"), ["file, data, json"], "{format}");
        assert_eq!(t("/epic | :traits"), ["dir"], "{format}");
        assert_eq!(t("/first | :traits"), ["symlink"], "{format}");
        assert_eq!(t("/.keeper | :traits"), ["file, hidden"], "{format}");
        assert_eq!(t("//*<data> | :name"), ["notes.json"], "{format}");
        assert_eq!(t("//*<hidden> | :name"), [".keeper"], "{format}");
        assert_eq!(
            t("//*<symlink>[:name != \"rooted\"] | :name"),
            ["first", "latest", "through", "gone"],
            "{format}"
        );
        assert_eq!(
            t("//*[:::extension = \"txt\"][:name != \"twin.txt\"] | :name"),
            ["iliad.txt"],
            "{format}"
        );
        // what a file answers of itself, a member answers, of its
        // time and mode what the archive stores
        assert_eq!(
            t("//iliad.txt | %(::size; ::extension; ::modified; ::mode; ::permissions)"),
            [
                "%(size = 39_B; extension = \"txt\"; modified = 2023-11-14T22:13:20Z; mode = \
                 33184; permissions = \"640\")"
            ],
            "{format}"
        );
        // (a member has no pathname)
        assert_eq!(
            t("//iliad.txt | %(:::is-file; :::is-dir; :::fspath)"),
            ["%(is-file = true; is-dir = false; fspath = null)"],
            "{format}"
        );
        assert_eq!(
            t("/epic | %(:::is-file; :::is-dir; :::modified; :::permissions)"),
            [
                "%(is-file = false; is-dir = true; modified = 2023-11-14T22:13:20Z; permissions \
                 = \"755\")"
            ],
            "{format}"
        );
        // a link reads through to what it names, inside the archive:
        // its value and its size are the file's, its extension its
        // own name's
        assert_eq!(t("/first::"), [POEM], "{format}");
        assert_eq!(t("/first->target"), ["/epic/iliad.txt"], "{format}");
        assert_eq!(
            t("//iliad.txt<-target | :name"),
            ["first", "through"],
            "{format}"
        );
        assert_eq!(
            t("/first | %(:::size; :::is-file; :::extension)"),
            ["%(size = 39_B; is-file = true; extension = null)"],
            "{format}"
        );
        // a link to a directory lends its children to a child step,
        // and a link through a link is walked to its end
        assert_eq!(t("/latest->target"), ["/epic"], "{format}");
        assert_eq!(t("/latest/iliad.txt::"), [POEM], "{format}");
        assert_eq!(t("/through::"), [POEM], "{format}");
        // and one that leads out of the archive leads to nothing
        assert!(t("/gone->target").is_empty(), "{format}");
        assert_eq!(t("/gone::"), [""], "{format}");
        assert_eq!(
            t("/gone | %(:::size; :::is-file)"),
            ["%(size = null; is-file = null)"],
            "{format}"
        );
    }
    // every key a file of a directory answers but its pathname, and
    // a zip's packed size beside them
    assert_eq!(
        values(&tar, "//iliad.txt | :meta"),
        ["size, is-dir, is-file, modified, extension, mode, permissions, encoding"]
    );
    assert_eq!(
        values(&zip, "//iliad.txt | :meta"),
        ["size, is-dir, is-file, modified, extension, mode, permissions, encoding, compressed"]
    );
    // A tar's own. A link to an absolute path leads to nothing. A
    // name hard-linked to a member is a file with that member's
    // content: it was passed by, as a symbolic link was. Every
    // member is listed, a dot file too.
    let t = |q: &str| values(&tar, q);
    assert!(t("/rooted->target").is_empty());
    assert_eq!(t("/twin.txt::"), [POEM]);
    assert_eq!(
        t("/twin.txt | %(:::size; :traits)"),
        ["%(size = 39_B; traits = @(\"file\"; \"text\"; \"txt\"))"]
    );
    assert_eq!(t("/room.tar.gz | :traits"), ["file, archive, gz, tar"]);
    assert_eq!(
        t("/* | :name"),
        [
            "epic",
            "notes.json",
            ".keeper",
            "room.tar.gz",
            "first",
            "latest",
            "through",
            "gone",
            "rooted",
            "twin.txt"
        ]
    );
}

/// A zip written on Windows holds a member's time in the NTFS extra
/// field, in ticks of a hundred nanoseconds since 1601, and holds no
/// Unix field: the instant is read from it, with its fraction.
#[test]
fn a_zip_members_time_is_read_from_the_ntfs_field_too() {
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut cursor);
        let mut o = zip::write::FileOptions::<zip::write::ExtendedFileOptions>::default();
        let ticks: u64 = (1_700_000_000 + 11_644_473_600) * 10_000_000 + 5_000_000;
        // the field: four bytes kept for later, the tag of the times,
        // their length, and the three times
        let mut field = vec![0u8; 4];
        field.extend_from_slice(&1u16.to_le_bytes());
        field.extend_from_slice(&24u16.to_le_bytes());
        for _ in 0..3 {
            field.extend_from_slice(&ticks.to_le_bytes());
        }
        // (the writer keeps the field's own number for itself: it is
        // written under another and set in the bytes below)
        o.add_extra_data(0xcafe, field.into_boxed_slice(), false)
            .unwrap();
        z.start_file("keeper.txt", o).unwrap();
        z.write_all(b"Briseis\n").unwrap();
        z.finish().unwrap();
    }
    let mut bytes = cursor.into_inner();
    let (written, ntfs) = ([0xfe, 0xca, 32, 0], [0x0a, 0x00, 32, 0]);
    let mut set = 0;
    for at in 0..bytes.len() - 4 {
        if bytes[at..at + 4] == written {
            bytes[at..at + 4].copy_from_slice(&ntfs);
            set += 1;
        }
    }
    // the member's own header and the directory's
    assert_eq!(set, 2);
    let a = ArchiveAdapter::from_zip_bytes(&bytes).unwrap();
    assert_eq!(
        values(&a, "/keeper.txt:::modified"),
        ["2023-11-14T22:13:20.5Z"]
    );
}
