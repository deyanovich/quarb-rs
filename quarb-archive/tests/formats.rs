//! Every archive format the crate reads, each told by its magic:
//! tar under gzip, xz, bzip2 and zstd; 7z; a zip whose members are
//! bzip2-compressed. One tree, five containers, one set of answers.

use quarb::QueryResult;
use quarb_archive::ArchiveAdapter;
use std::io::Write;
use std::path::PathBuf;

fn values(a: &ArchiveAdapter, q: &str) -> Vec<String> {
    match quarb::run(q, a).unwrap() {
        QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| a.locator(*n)).collect(),
    }
}

/// The tree: a catalogue and a note, under one directory.
fn tree(dir: &PathBuf) {
    std::fs::create_dir_all(dir.join("shelf")).unwrap();
    std::fs::write(
        dir.join("shelf/books.json"),
        r#"{"books": [{"title": "The Iliad"}, {"title": "The Odyssey"}]}"#,
    )
    .unwrap();
    std::fs::write(dir.join("shelf/note.txt"), "Гнев, богиня, воспой\n").unwrap();
}

fn plain_tar(dir: &PathBuf) -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    b.append_dir_all("shelf", dir.join("shelf")).unwrap();
    b.into_inner().unwrap()
}

fn check(a: &ArchiveAdapter) {
    assert_eq!(values(a, "//note.txt::"), ["Гнев, богиня, воспой\n"]);
    assert_eq!(values(a, "//books.json:::size"), ["61_B"]);
    assert_eq!(values(a, "/shelf/* @| count"), ["2"]);
}

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "quarb-archive-formats-{}-{tag}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    tree(&dir);
    dir
}

#[test]
fn tar_under_every_compression() {
    let dir = fixture("tar");
    let tar = plain_tar(&dir);
    // gzip
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&tar).unwrap();
    std::fs::write(dir.join("a.tar.gz"), gz.finish().unwrap()).unwrap();
    // xz
    let mut xz = Vec::new();
    lzma_rs::xz_compress(&mut std::io::Cursor::new(&tar), &mut xz).unwrap();
    std::fs::write(dir.join("a.tar.xz"), xz).unwrap();
    // bzip2
    let mut bz = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
    bz.write_all(&tar).unwrap();
    std::fs::write(dir.join("a.tar.bz2"), bz.finish().unwrap()).unwrap();
    // zstd
    let zst = ruzstd::encoding::compress_to_vec(
        std::io::Cursor::new(&tar),
        ruzstd::encoding::CompressionLevel::Fastest,
    );
    std::fs::write(dir.join("a.tar.zst"), zst).unwrap();
    // plain, by extension
    std::fs::write(dir.join("a.tar"), &tar).unwrap();
    for name in ["a.tar.gz", "a.tar.xz", "a.tar.bz2", "a.tar.zst", "a.tar"] {
        let a = ArchiveAdapter::open(&dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        check(&a);
    }
    // the in-memory door tells the compression the same way
    let a = ArchiveAdapter::from_tar_bytes(&std::fs::read(dir.join("a.tar.xz")).unwrap()).unwrap();
    check(&a);
}

#[test]
fn seven_zip() {
    let dir = fixture("7z");
    sevenz_rust::compress_to_path(dir.join("shelf"), dir.join("a.7z")).unwrap();
    let a = ArchiveAdapter::open(&dir.join("a.7z")).unwrap();
    // 7z stores the directory's content at the top: no `shelf/`
    assert_eq!(values(&a, "/note.txt::"), ["Гнев, богиня, воспой\n"]);
    assert_eq!(values(&a, "/* @| count"), ["2"]);
    assert_eq!(values(&a, "/books.json:::size"), ["61_B"]);
}

#[test]
fn zip_with_bzip2_members() {
    let dir = fixture("zipbz");
    let f = std::fs::File::create(dir.join("a.zip")).unwrap();
    let mut z = zip::ZipWriter::new(f);
    let opts =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Bzip2);
    z.start_file("shelf/note.txt", opts).unwrap();
    z.write_all("Гнев, богиня, воспой\n".as_bytes()).unwrap();
    z.start_file("shelf/books.json", opts).unwrap();
    z.write_all(br#"{"books": [{"title": "The Iliad"}, {"title": "The Odyssey"}]}"#)
        .unwrap();
    z.finish().unwrap();
    let a = ArchiveAdapter::open(&dir.join("a.zip")).unwrap();
    check(&a);
}

#[test]
fn an_unknown_container_is_refused() {
    let dir = fixture("refuse");
    std::fs::write(dir.join("x.bin"), b"\x00\x01\x02\x03\x04\x05\x06").unwrap();
    let err = ArchiveAdapter::open(&dir.join("x.bin"))
        .err()
        .map(|e| e.to_string());
    assert!(
        err.as_deref()
            .is_some_and(|e| e.contains("zip, 7z, rar, chm, mhtml, or tar")),
        "{err:?}"
    );
}

/// An archive is told by its bytes under any name: a plain tar by
/// its first block (a header's checksum), the compressed ones and
/// the zip by their magic; `.TAR` in any case. A compressed file
/// that holds one file and no tar is said to be no tar, and its
/// bytes are what a front-end mounts in its place.
#[test]
fn an_archive_is_told_by_its_bytes_under_any_name() {
    let dir = fixture("told-by-bytes");
    let tar = plain_tar(&dir);
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&tar).unwrap();
    let gz = gz.finish().unwrap();
    let mut xz = Vec::new();
    lzma_rs::xz_compress(&mut std::io::Cursor::new(&tar), &mut xz).unwrap();
    let mut bz = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
    bz.write_all(&tar).unwrap();
    let bz = bz.finish().unwrap();
    let zst = ruzstd::encoding::compress_to_vec(
        std::io::Cursor::new(&tar),
        ruzstd::encoding::CompressionLevel::Fastest,
    );
    for (name, bytes) in [
        ("backup.dat", &tar),
        ("P.TAR", &tar),
        ("backup-gz.dat", &gz),
        ("backup-xz.dat", &xz),
        ("backup-bz2.dat", &bz),
        ("backup-zst.dat", &zst),
    ] {
        std::fs::write(dir.join(name), bytes).unwrap();
        assert!(
            quarb_archive::sniff(&bytes[..bytes.len().min(512)]),
            "{name}"
        );
        let a = ArchiveAdapter::open(&dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(values(&a, "/shelf/* @| count"), ["2"], "{name}");
        check(&a);
    }
    // what is no archive: a text, a document, three letters that
    // open a bzip2 stream and nothing more
    for head in [
        &b"Sing, goddess, the wrath of Achilles"[..],
        b"{\"keeper\": \"Callimachus\"}",
        b"BZhello, a text",
        &[0u8; 512][..],
    ] {
        assert!(!quarb_archive::sniff(head), "{head:?}");
    }
    // a compressed file that holds one file: no tar, and said so
    let mut one = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    one.write_all(b"{\"keeper\": \"Callimachus\"}\n").unwrap();
    let one = one.finish().unwrap();
    std::fs::write(dir.join("notes.json.gz"), &one).unwrap();
    let err = ArchiveAdapter::open(&dir.join("notes.json.gz"))
        .err()
        .map(|e| e.to_string())
        .unwrap();
    assert!(err.contains("holds no tar"), "{err}");
    assert!(ArchiveAdapter::from_tar_bytes(&one).is_err());
    // its bytes, for the front-end that mounts the file inside
    let mut inner = Vec::new();
    assert!(
        quarb_archive::decompress_lone(&dir.join("notes.json.gz"), &mut inner, 1 << 20).unwrap()
    );
    assert_eq!(inner, b"{\"keeper\": \"Callimachus\"}\n");
    // past the bound it is refused
    let mut sink = Vec::new();
    let err = quarb_archive::decompress_lone(&dir.join("notes.json.gz"), &mut sink, 8)
        .err()
        .map(|e| e.to_string())
        .unwrap();
    assert!(err.contains("exceed 8 bytes decompressed"), "{err}");
    // a compressed tar is an archive, and a file that is not
    // compressed is nothing of the kind: neither is unpacked
    let mut sink = Vec::new();
    assert!(
        !quarb_archive::decompress_lone(&dir.join("backup-gz.dat"), &mut sink, 1 << 20).unwrap()
    );
    assert!(!quarb_archive::decompress_lone(&dir.join("backup.dat"), &mut sink, 1 << 20).unwrap());
    assert!(sink.is_empty());
    // an archive of no members still opens (a stream of nothing, a
    // block of zeros)
    std::fs::write(dir.join("none.tar"), b"").unwrap();
    assert_eq!(
        values(
            &ArchiveAdapter::open(&dir.join("none.tar")).unwrap(),
            "//* @| count"
        ),
        ["0"]
    );
    std::fs::write(dir.join("zeros.tar"), [0u8; 1024]).unwrap();
    assert!(ArchiveAdapter::open(&dir.join("zeros.tar")).is_ok());
}

/// A member that is an archive itself hands over its bytes (a zip's
/// read on demand, a tar's kept at the open), and they open as an
/// archive under the holder's rule: what a nested archive grafts
/// from.
#[test]
fn a_member_that_is_an_archive_hands_over_its_bytes() {
    let dir = fixture("nested");
    let tar = plain_tar(&dir);
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&tar).unwrap();
    let gz = gz.finish().unwrap();
    // a zip holding a tar.gz and a note
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("inner/shelf.tar.gz", o).unwrap();
        z.write_all(&gz).unwrap();
        z.start_file("manifest.txt", o).unwrap();
        z.write_all(b"one shelf").unwrap();
        z.finish().unwrap();
    }
    let outer_zip = buf.into_inner();
    // a tar holding that zip
    let mut b = tar::Builder::new(Vec::new());
    let mut h = tar::Header::new_gnu();
    h.set_size(outer_zip.len() as u64);
    h.set_mode(0o644);
    h.set_cksum();
    b.append_data(&mut h, "crate.zip", &outer_zip[..]).unwrap();
    let outer_tar = b.into_inner().unwrap();

    let find = |a: &ArchiveAdapter, q: &str| match quarb::run(q, a).unwrap() {
        QueryResult::Nodes(ns) => ns[0],
        QueryResult::Values(_) => panic!("{q}: values"),
    };
    // from a tar: the zip's bytes were kept
    let t = ArchiveAdapter::from_tar_bytes(&outer_tar).unwrap();
    let zip_bytes = t.member_bytes(find(&t, "/crate.zip")).unwrap();
    assert_eq!(zip_bytes, outer_zip);
    // from a zip: the tar.gz's bytes are read now
    let z = ArchiveAdapter::from_bytes(&zip_bytes).unwrap();
    let gz_bytes = z.member_bytes(find(&z, "/inner/shelf.tar.gz")).unwrap();
    check(&ArchiveAdapter::from_bytes(&gz_bytes).unwrap());
    // a member that is no archive: a zip reads it, a tar kept none
    assert_eq!(
        z.member_bytes(find(&z, "/manifest.txt")).as_deref(),
        Some(&b"one shelf"[..])
    );
    let plain = ArchiveAdapter::from_tar_bytes(&tar).unwrap();
    assert!(
        plain
            .member_bytes(find(&plain, "/shelf/note.txt"))
            .is_none()
    );
}

/// Finding 20: a tar (or 7z) archive is held in memory, so its
/// decompressed size is bounded at open — past the bound the open
/// is refused naming the member it stopped at; an xz stream, which
/// lzma-rs decodes whole, stops at the bound inside the stream.
#[test]
fn an_archive_past_the_memory_bound_is_refused() {
    let dir = fixture("bound");
    let tar = plain_tar(&dir);
    std::fs::write(dir.join("a.tar"), &tar).unwrap();
    let mut xz = Vec::new();
    lzma_rs::xz_compress(&mut std::io::Cursor::new(&tar), &mut xz).unwrap();
    std::fs::write(dir.join("a.tar.xz"), xz).unwrap();
    let err = ArchiveAdapter::open_bounded(&dir.join("a.tar"), Default::default(), 8)
        .err()
        .map(|e| e.to_string())
        .unwrap();
    assert!(err.contains("exceed 8 bytes decompressed"), "{err}");
    let err = ArchiveAdapter::open_bounded(&dir.join("a.tar.xz"), Default::default(), 8)
        .err()
        .map(|e| e.to_string())
        .unwrap();
    assert!(err.contains("(xz stream)"), "{err}");
    // The xz check reads the declared sizes, never the stream: a
    // bound just under the tar's size refuses, one comfortably
    // over it opens (lzma-rs's writer stores rather than
    // compresses, so the compressed form is the larger of the two
    // and is bounded as well).
    assert!(
        ArchiveAdapter::open_bounded(
            &dir.join("a.tar.xz"),
            Default::default(),
            tar.len() as u64 - 1
        )
        .is_err()
    );
    ArchiveAdapter::open_bounded(
        &dir.join("a.tar.xz"),
        Default::default(),
        2 * tar.len() as u64,
    )
    .unwrap_or_else(|e| panic!("tar of {} bytes: {e}", tar.len()));
    assert!(ArchiveAdapter::open_bounded(&dir.join("a.tar"), Default::default(), 1 << 20).is_ok());
}

/// A stored zip with one member under a raw (undeclared) name —
/// the shape a legacy archiver writes under its code page.
fn raw_zip(name: &[u8], data: &[u8]) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut c: u32 = 0xFFFF_FFFF;
        for &b in data {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    (c >> 1) ^ 0xEDB8_8320
                } else {
                    c >> 1
                };
            }
        }
        !c
    }
    let crc = crc32(data).to_le_bytes();
    let size = (data.len() as u32).to_le_bytes();
    let nlen = (name.len() as u16).to_le_bytes();
    let mut out = Vec::new();
    // Local file header: no flags (no UTF-8 bit), stored.
    out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    out.extend_from_slice(&crc);
    out.extend_from_slice(&size);
    out.extend_from_slice(&size);
    out.extend_from_slice(&nlen);
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(name);
    out.extend_from_slice(data);
    let cd = out.len() as u32;
    out.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02, 20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    out.extend_from_slice(&crc);
    out.extend_from_slice(&size);
    out.extend_from_slice(&size);
    out.extend_from_slice(&nlen);
    out.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    out.extend_from_slice(name);
    let cd_size = (out.len() as u32 - cd).to_le_bytes();
    out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0, 1, 0, 1, 0]);
    out.extend_from_slice(&cd_size);
    out.extend_from_slice(&cd.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}

/// Finding 22: an entry name is bytes under the mount's rule —
/// strict UTF-8 by default, `?encoding=` for an archive written
/// under a legacy code page — never the format's CP437 guess.
#[test]
fn zip_entry_names_decode_under_the_mounts_rule() {
    let dir = fixture("names");
    // «привет.txt» in CP866, no UTF-8 flag.
    let bytes = raw_zip(b"\xaf\xe0\xa8\xa2\xa5\xe2.txt", b"ok\n");
    let path = dir.join("ru.zip");
    std::fs::write(&path, bytes).unwrap();
    let err = match ArchiveAdapter::open(&path) {
        Err(e) => e.to_string(),
        Ok(_) => panic!("decoded where a refusal was due"),
    };
    assert!(err.contains("?encoding="), "{err}");
    let d = quarb::source::SourceDecoding::default()
        .with_option(Some("cp866"))
        .unwrap();
    let a = ArchiveAdapter::open_with_decoding(&path, d).unwrap();
    assert_eq!(values(&a, "/'привет.txt'::"), ["ok\n"]);
}

/// A 7z inside an archive is opened where it stands, from its bytes,
/// as a zip or a tar inside one is (the manual's "to any depth"). It
/// was taken for a tar and told as a file that holds no tar. A RAR
/// inside an archive is not opened, its reader taking a file on a
/// disk, and says so in words of its own.
#[test]
fn a_7z_inside_an_archive_opens_from_its_bytes() {
    let dir = fixture("7z-inside");
    sevenz_rust::compress_to_path(dir.join("shelf"), dir.join("a.7z")).unwrap();
    let inner = std::fs::read(dir.join("a.7z")).unwrap();
    let a = ArchiveAdapter::from_bytes(&inner).unwrap();
    assert_eq!(values(&a, "/note.txt::"), ["Гнев, богиня, воспой\n"]);
    assert_eq!(values(&a, "/* @| count"), ["2"]);
    // through the composed view: a zip that holds the 7z, and a path
    // that runs through both
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut cursor);
        z.start_file("room/a.7z", zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(&inner).unwrap();
        z.finish().unwrap();
    }
    let outer = quarb_compose::ComposeAdapter::new(
        ArchiveAdapter::from_zip_bytes(&cursor.into_inner()).unwrap(),
    )
    .with_source_bytes(quarb_compose::archive_member_bytes);
    let through = match quarb::run("/room/a.7z/note.txt::", &outer).unwrap() {
        QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        QueryResult::Nodes(_) => Vec::new(),
    };
    assert_eq!(through, ["Гнев, богиня, воспой\n"]);
    // and a RAR inside a zip is told of where a path enters it, the
    // notation named once ("as archive: archive: …" it read)
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut cursor);
        z.start_file("room/a.rar", zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(b"Rar!\x1a\x07\x01\x00 and what follows")
            .unwrap();
        z.finish().unwrap();
    }
    let outer = quarb_compose::ComposeAdapter::new(
        ArchiveAdapter::from_zip_bytes(&cursor.into_inner()).unwrap(),
    )
    .with_source_bytes(quarb_compose::archive_member_bytes);
    let _ = quarb::take_at_mount();
    quarb::run("/room/a.rar/note.txt::", &outer).unwrap();
    let told: Vec<String> = quarb::take_at_mount().iter().map(|d| d.line()).collect();
    assert_eq!(
        told,
        [
            "warning READING (/room/a.rar): '/room/a.rar' could not be read as archive: rar: a RAR \
          inside another archive is not opened (its reader takes a file, and this one is a \
          member): unpack it and mount it alone; it answers as a node with no children. Repair \
          or unpack it: qua man READING"
        ]
    );
    let rar = ArchiveAdapter::from_bytes(b"Rar!\x1a\x07\x01\x00 and what follows")
        .err()
        .unwrap()
        .to_string();
    assert_eq!(
        rar,
        "archive: rar: a RAR inside another archive is not opened (its reader takes a file, and \
         this one is a member): unpack it and mount it alone"
    );
}
