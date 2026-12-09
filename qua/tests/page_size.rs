//! A page of the web reading answers `:::size` (the user's ruling of
//! 2026-12-03, relayed by lang as AS57: "Yes, web readings should
//! provide :::size on a page"): the length in bytes of the page's
//! source as the reading received it, a quantity as a file's and an
//! archive member's is. The file in the directory and the member of the
//! archive answer their own length, not the length of their text: a
//! page stored in another encoding is shorter than its text in
//! UTF-8. The name is `:::size` alone: a page's properties are its
//! own data, an open surface, and no `::size` reads the length
//! (ruling #29; quarb-web/tests/memory.rs holds that).

use std::io::Write as _;
use std::path::{Path, PathBuf};

const INDEX: &[u8] = b"<!doctype html><html><head><title>Commedia</title></head>\
<body><h1>Commedia</h1><p><a href=\"canti/inferno.html\">Inferno</a></p></body></html>\n";

/// A page in windows-1252: `ch\xe9` is one byte here and two in
/// UTF-8.
const INFERNO: &[u8] = b"<!doctype html><html><head><meta charset=\"windows-1252\">\
<title>Inferno</title></head><body><p>Nel mezzo del cammin di nostra vita mi ritrovai \
per una selva oscura, ch\xe9 la diritta via era smarrita.</p></body></html>\n";

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-pagesize-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("site/canti")).unwrap();
    std::fs::write(dir.join("site/index.html"), INDEX).unwrap();
    std::fs::write(dir.join("site/canti/inferno.html"), INFERNO).unwrap();
    // the same two pages in a zip and in a gzipped tar
    let mut z = zip::ZipWriter::new(std::fs::File::create(dir.join("site.zip")).unwrap());
    let o = zip::write::SimpleFileOptions::default();
    z.start_file("index.html", o).unwrap();
    z.write_all(INDEX).unwrap();
    z.start_file("canti/inferno.html", o).unwrap();
    z.write_all(INFERNO).unwrap();
    z.finish().unwrap();
    let gz = flate2::write::GzEncoder::new(
        std::fs::File::create(dir.join("site.tar.gz")).unwrap(),
        flate2::Compression::default(),
    );
    let mut t = tar::Builder::new(gz);
    for (name, body) in [("index.html", INDEX), ("canti/inferno.html", INFERNO)] {
        let mut h = tar::Header::new_gnu();
        h.set_size(body.len() as u64);
        h.set_mode(0o644);
        h.set_cksum();
        t.append_data(&mut h, name, body).unwrap();
    }
    t.into_inner().unwrap().finish().unwrap();
    dir
}

/// `qua` over a query and a target: standard output, lines joined
/// by one space.
fn ok(dir: &Path, query: &str, target: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args([query, target])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{query} {target}: {err}");
    assert_eq!(err, "", "{query} {target}");
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn a_page_answers_the_length_of_its_source() {
    let d = fixture("size");
    let (index, inferno) = (INDEX.len(), INFERNO.len());
    for target in ["web:site/", "web:site.zip", "web:site.tar.gz"] {
        assert_eq!(
            ok(&d, "//page | %(::path; :::size)", target),
            format!(
                r#"%(path = "index.html"; size = {index}_B) %(path = "canti/inferno.html"; size = {inferno}_B)"#
            ),
            "{target}"
        );
        // a quantity, with no cast: it compares, sums and converts
        assert_eq!(
            ok(&d, "//page | :::size | type", target),
            "quantity quantity",
            "{target}"
        );
        assert_eq!(
            ok(&d, "//page[:::size > 200_B]::path", target),
            "canti/inferno.html",
            "{target}"
        );
        assert_eq!(
            ok(&d, "//page | :::size @| sum", target),
            format!("{}_B", index + inferno),
            "{target}"
        );
        assert_eq!(
            ok(&d, "//page[1] | :::size<_KiB>", target),
            "0.138671875_KiB",
            "{target}"
        );
        // a directory of the site has no source
        assert_eq!(ok(&d, "//dir | :::size", target), "null", "{target}");
    }
    // the file's own answer, for the same bytes
    assert_eq!(
        ok(&d, "/canti/inferno.html | :::size", "site/"),
        format!("{inferno}_B")
    );
    let _ = std::fs::remove_dir_all(&d);
}
