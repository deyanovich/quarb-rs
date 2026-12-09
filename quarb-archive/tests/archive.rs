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
