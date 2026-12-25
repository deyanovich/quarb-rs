//! Zip and tar fixtures built in-test.
use quarb_archive::ArchiveAdapter;

fn values(a: &ArchiveAdapter, q: &str) -> Vec<String> {
    match quarb::run(q, a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.locator(n)).collect(),
    }
}

#[test]
fn zip_tree_and_content() {
    let dir = std::env::temp_dir().join("quarb-archive-test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.zip");
    let f = std::fs::File::create(&path).unwrap();
    let mut z = zip::ZipWriter::new(f);
    let o = zip::write::SimpleFileOptions::default();
    use std::io::Write as _;
    z.start_file("data/a.txt", o).unwrap();
    z.write_all(b"alpha").unwrap();
    z.start_file("data/b.txt", o).unwrap();
    z.write_all(b"beta").unwrap();
    z.start_file("top.txt", o).unwrap();
    z.write_all(b"top").unwrap();
    z.finish().unwrap();

    let a = ArchiveAdapter::open(&path).unwrap();
    assert_eq!(values(&a, "//*<file> @| count"), ["3"]);
    assert_eq!(values(&a, "/data/a.txt::"), ["alpha"]);
    // Sizes are typed byte quantities; totals stay typed.
    assert_eq!(values(&a, "/data/*:::size @| sum"), ["9_B"]);
    assert_eq!(values(&a, "/top.txt:::size"), ["3_B"]);
}

/// A zip held in memory reads as the file does: the form a host has
/// that was handed the archive's bytes.
#[test]
fn zip_from_bytes() {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let o = zip::write::SimpleFileOptions::default();
        use std::io::Write as _;
        z.start_file("data/a.txt", o).unwrap();
        z.write_all(b"alpha").unwrap();
        z.start_file("top.txt", o).unwrap();
        z.write_all(b"top").unwrap();
        z.finish().unwrap();
    }
    let bytes = buf.into_inner();
    for a in [
        ArchiveAdapter::from_zip_bytes(&bytes).unwrap(),
        // told by its first bytes
        ArchiveAdapter::from_bytes(&bytes).unwrap(),
    ] {
        assert_eq!(values(&a, "//*<file> @| count"), ["2"]);
        assert_eq!(values(&a, "/data/a.txt::"), ["alpha"]);
        // read once, then from what was kept
        assert_eq!(values(&a, "/data/a.txt::"), ["alpha"]);
        assert_eq!(values(&a, "/top.txt::"), ["top"]);
    }
    // no zip and no tar
    assert!(ArchiveAdapter::from_zip_bytes(b"not an archive").is_err());
}

/// The files a store builds from are keyed by each entry's path as
/// the archive holds it, whatever its names are made of: a locator
/// writes a name in quotes where a bare step would not spell it, and
/// a store's key is no locator.
#[test]
fn a_file_is_keyed_by_its_path_as_stored() {
    let bytes = {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let mut ar = tar::Builder::new(gz);
        for (path, text) in [
            ("wiki/Persuasion.html", "one"),
            ("wiki/Emma_(Austen).html", "two"),
            ("wiki/Emma_(Austen)/Chapter_1.html", "three"),
            ("wiki/Author:Jane_Austen.html", "four"),
        ] {
            let mut h = tar::Header::new_gnu();
            h.set_size(text.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            ar.append_data(&mut h, path, text.as_bytes()).unwrap();
        }
        ar.into_inner().unwrap().finish().unwrap()
    };
    let a = ArchiveAdapter::from_tar_bytes(&bytes).unwrap();
    let mut files: Vec<(String, String)> = a.files();
    files.sort();
    assert_eq!(
        files,
        [
            ("wiki/Author:Jane_Austen.html", "four"),
            ("wiki/Emma_(Austen).html", "two"),
            ("wiki/Emma_(Austen)/Chapter_1.html", "three"),
            ("wiki/Persuasion.html", "one"),
        ]
        .map(|(p, t)| (p.to_string(), t.to_string()))
    );
    assert!(a.undecoded().is_empty());
    // the locator is the printed form, and reads as a query
    let mut printed = values(&a, "/wiki/*");
    printed.sort();
    assert_eq!(
        printed,
        [
            "/wiki/\"Author:Jane_Austen.html\"",
            "/wiki/\"Emma_(Austen)\"",
            "/wiki/\"Emma_(Austen).html\"",
            "/wiki/Persuasion.html",
        ]
    );
}

/// A tarball held in memory reads like one on disk.
#[test]
fn tar_from_bytes() {
    let bytes = {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let mut ar = tar::Builder::new(gz);
        let mut h = tar::Header::new_gnu();
        h.set_size(5);
        h.set_mode(0o644);
        h.set_cksum();
        ar.append_data(&mut h, "d/a.txt", &b"alpha"[..]).unwrap();
        ar.into_inner().unwrap().finish().unwrap()
    };
    let a = ArchiveAdapter::from_tar_bytes(&bytes).unwrap();
    assert_eq!(values(&a, "/d/a.txt::"), vec!["alpha"]);
    assert!(ArchiveAdapter::from_tar_bytes(b"PK\x03\x04 not a tar").is_err());
}

/// What an archive that cannot be opened says, in the file's own
/// terms. The words were a library's own: tar's "failed to read
/// entire block", the gzip reader's "unexpected end of file", the zip
/// reader's "Could not find EOCD" and "Invalid CDFH offset in EOCD",
/// a cut xz stream refused in the words of the size bound, and a
/// packing the reader does not unpack read as a text, "not valid
/// UTF-8 at byte 6". A cause was printed twice, since the error held
/// it both in its sentence and as its source.
#[test]
fn an_archive_that_does_not_open_says_why_in_its_own_terms() {
    use std::io::Write as _;
    let dir = tempfile::tempdir().unwrap();
    let said = |name: &str, bytes: &[u8]| -> String {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        match ArchiveAdapter::open(&path) {
            Ok(_) => "opened".to_string(),
            Err(e) => {
                // (the cause is said once: the error is no link to it)
                assert!(std::error::Error::source(&e).is_none(), "{name}");
                e.to_string()
            }
        }
    };
    let tar = |packed: bool| -> Vec<u8> {
        let text = "Sing, O goddess, the anger of Achilles son of Peleus. ".repeat(400);
        let mut h = tar::Header::new_gnu();
        h.set_size(text.len() as u64);
        h.set_mode(0o644);
        h.set_cksum();
        if packed {
            let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            let mut ar = tar::Builder::new(gz);
            ar.append_data(&mut h, "epic/iliad.txt", text.as_bytes())
                .unwrap();
            ar.into_inner().unwrap().finish().unwrap()
        } else {
            let mut ar = tar::Builder::new(Vec::new());
            ar.append_data(&mut h, "epic/iliad.txt", text.as_bytes())
                .unwrap();
            ar.into_inner().unwrap()
        }
    };
    // a tar and its packings, cut in the middle
    let plain = tar(false);
    assert_eq!(said("whole.tar", &plain), "opened");
    assert_eq!(
        said("cut.tar", &plain[..plain.len() / 2]),
        "archive: the file is cut short: the tar ends before its last member does"
    );
    let gz = tar(true);
    assert_eq!(
        said("cut.tar.gz", &gz[..gz.len() / 2]),
        "archive: the file is cut short: the gzip stream has no end"
    );
    let mut xz = Vec::new();
    lzma_rs::xz_compress(&mut std::io::Cursor::new(&plain), &mut xz).unwrap();
    assert_eq!(said("whole.tar.xz", &xz), "opened");
    assert_eq!(
        said("cut.tar.xz", &xz[..xz.len() / 2]),
        "archive: the file is cut short: the xz stream has no index at its end"
    );
    // a zip cut before its directory, and the volumes of a split one
    let zip = {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("epic/iliad.txt", o).unwrap();
        z.write_all(b"Sing, O goddess").unwrap();
        z.finish().unwrap().into_inner()
    };
    assert_eq!(said("whole.zip", &zip), "opened");
    assert_eq!(
        said("cut.zip", &zip[..zip.len() / 2]),
        "archive: the zip has no directory at its end: the file is cut short, or it is one \
         volume of a split archive"
    );
    let split = "of a split zip archive; a split archive is not read, since its members and \
                 its directory are in several files";
    let mut first = b"PK\x07\x08".to_vec();
    first.extend_from_slice(&zip[..zip.len() / 2]);
    assert_eq!(
        said("first.zip", &first),
        format!("archive: the first volume {split}")
    );
    // (the end record of a last volume: the number of its volume,
    // and a directory that starts in a volume before it)
    let mut last = b"PK\x03\x04 the tail of a member".to_vec();
    last.extend_from_slice(b"PK\x05\x06");
    last.extend_from_slice(&68u16.to_le_bytes());
    last.extend_from_slice(&67u16.to_le_bytes());
    last.extend_from_slice(&1u16.to_le_bytes());
    last.extend_from_slice(&5u16.to_le_bytes());
    last.extend_from_slice(&230u32.to_le_bytes());
    last.extend_from_slice(&1_000_000u32.to_le_bytes());
    last.extend_from_slice(&0u16.to_le_bytes());
    assert_eq!(
        said("last.zip", &last),
        format!("archive: the last volume {split}")
    );
    // a packing the reader does not unpack: by its first bytes, or
    // by its name where the packing has no mark
    let unpacked = |packing: &str| {
        format!(
            "archive: the file is packed with {packing}, which this reader does not unpack; it \
             unpacks gzip, xz, lzma, bzip2 and zstd"
        )
    };
    assert_eq!(
        said("t.tar.lz4", b"\x04\x22\x4D\x18\x64\x40\xa7 bytes"),
        unpacked("lz4")
    );
    assert_eq!(
        said("t.tar.Z", b"\x1f\x9d\x90 bytes"),
        unpacked("compress (.Z)")
    );
    // The packing's own check of the whole stream is held: it stands
    // after the tar's two empty blocks, in the stream's trailer, which
    // was never read. A tar under gzip with a wrong checksum, and one
    // cut inside its last bytes, were read with nothing said (lang's
    // finding of 2026-12-21).
    let mut damaged = gz.clone();
    let crc = damaged.len() - 6;
    damaged[crc] ^= 0xff;
    assert_eq!(
        said("damaged.tar.gz", &damaged),
        "archive: a checksum of the archive does not hold: the file is damaged or cut short"
    );
    assert_eq!(
        said("trailer.tar.gz", &gz[..gz.len() - 3]),
        "archive: the file is cut short: the gzip stream has no end"
    );
    // a tar under the older lzma is read, by its name (ruled
    // 2026-12-21, lang's L27), and a cut one says so
    let mut lzma = Vec::new();
    lzma_rs::lzma_compress(&mut std::io::Cursor::new(&plain), &mut lzma).unwrap();
    assert_eq!(said("whole.tar.lzma", &lzma), "opened");
    assert_eq!(said("whole.tlz", &lzma), "opened");
    assert_eq!(
        said("cut.tar.lzma", &lzma[..lzma.len() / 2]),
        "archive: the file is cut short: the lzma stream has no end"
    );
    // and a file compressed alone under it is unpacked as the files
    // under the other four endings are (the same ruling, by lang's
    // reading of it)
    let keeper = br#"{"keeper": "Callimachus"}"#;
    let mut lone = Vec::new();
    lzma_rs::lzma_compress(&mut std::io::Cursor::new(&keeper[..]), &mut lone).unwrap();
    let path = dir.path().join("keeper.json.lzma");
    std::fs::write(&path, &lone).unwrap();
    assert!(quarb_archive::compression_extension("lzma"));
    let mut unpacked = Vec::new();
    assert!(quarb_archive::decompress_lone(&path, &mut unpacked, 1 << 20).unwrap());
    assert_eq!(unpacked, keeper);
    // and a file that is none of these, as before
    assert_eq!(
        said("notes.zip", b"plain words, no archive"),
        "archive: unrecognized format (expected zip, 7z, rar, chm, mhtml, or tar plain / gzip / \
         xz / bzip2 / zstd)"
    );
}
