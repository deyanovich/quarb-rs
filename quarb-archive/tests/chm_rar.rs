//! CHM through libchm (a found file: PyWin32.chm from the pywin32
//! wheel, read from `tests/fixtures/` or `$QUARB_CHM_FIXTURE`,
//! the test standing down when neither holds it — 2.6 MB is not
//! checked in) and RAR behind the `rar` feature (a tiny archive
//! from the unrar crate's own test data).

use quarb::{ArborAdapter, QueryResult};
use quarb_archive::ArchiveAdapter;

fn values<A: ArborAdapter>(a: &A, q: &str) -> Vec<String> {
    match quarb::run(q, a).unwrap() {
        QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| a.name(*n).unwrap_or_default()).collect(),
    }
}

fn chm_fixture() -> Option<std::path::PathBuf> {
    let local = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/PyWin32.chm");
    if local.exists() {
        return Some(local);
    }
    std::env::var_os("QUARB_CHM_FIXTURE")
        .map(std::path::PathBuf::from)
        .filter(|p| p.exists())
}

#[test]
fn a_chm_is_an_archive_of_pages() {
    let Some(path) = chm_fixture() else {
        eprintln!(
            "no CHM fixture (tests/fixtures/PyWin32.chm or $QUARB_CHM_FIXTURE): standing down"
        );
        return;
    };
    let a = ArchiveAdapter::open(&path).unwrap();
    let n: usize = values(&a, "//*<file> @| count")[0].parse().unwrap();
    assert!(n > 1000, "{n} members");
    // The pages are held in memory, so the file is held to the
    // bound a tar is: past it the open is refused, naming a member.
    let err = ArchiveAdapter::open_bounded(&path, Default::default(), 1024)
        .err()
        .map(|e| e.to_string())
        .unwrap();
    assert!(err.contains("exceed 1024 bytes decompressed"), "{err}");
    // The system records are not members; the sitemap is.
    assert_eq!(values(&a, "/*[:name == (/^[#$]/)] @| count"), ["0"]);
    assert_eq!(values(&a, "//*[:name == (/\\.hhc$/)] @| count"), ["1"]);
    // An HTML page reads as HTML through the compose graft.
    let a = quarb_compose::ComposeAdapter::new(ArchiveAdapter::open(&path).unwrap());
    let titles = values(&a, "//*[:name == (/\\.html$/)][1]//title::");
    assert_eq!(titles.len(), 1, "{titles:?}");
    assert!(!titles[0].is_empty());
}

#[test]
fn a_rar_is_read_only_with_the_feature() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/unicode.rar");
    let opened = ArchiveAdapter::open(&path);
    if cfg!(feature = "rar") {
        let a = opened.unwrap();
        let names = values(&a, "//*<file> | :name");
        assert!(!names.is_empty(), "{names:?}");
        // held in memory, so bounded as a tar is: the header's size
        // is checked before the member is read
        let err = ArchiveAdapter::open_bounded(&path, Default::default(), 1)
            .err()
            .map(|e| e.to_string())
            .unwrap();
        assert!(err.contains("exceed 1 bytes decompressed"), "{err}");
    } else {
        let e = opened.err().map(|e| e.to_string()).unwrap_or_default();
        assert!(e.contains("`rar` feature"), "{e}");
    }
}

/// A member of a RAR under a password is listed from its header and
/// not read: its value is null and READING names it, as a zip's is
/// (the user's ruling of 2026-12-21, lang's L28), and the members
/// beside it are read. The library ends the archive at the read that
/// fails, so the whole mount was refused. The file is the unrar
/// crate's own test data, as `unicode.rar` is: one member,
/// `.gitignore`, its data encrypted and its header plain.
#[test]
fn a_rar_member_under_a_password_is_listed_and_told_of() {
    if !cfg!(feature = "rar") {
        return;
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/crypted.rar");
    let a = ArchiveAdapter::open(&path).unwrap();
    let _ = quarb::take_at_mount();
    let (result, diagnostics) = quarb::run_told_with_defs(
        "//* | %(:path; :::size; v = ::)",
        &quarb::Defs::default(),
        &a,
    )
    .unwrap();
    let values: Vec<String> = match result {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect(),
        quarb::QueryResult::Nodes(_) => Vec::new(),
    };
    assert_eq!(
        values,
        [r#"%(path = "/.gitignore"; size = 18_B; v = null)"#]
    );
    let lines: Vec<String> = quarb::take_at_mount()
        .iter()
        .chain(diagnostics.iter())
        .map(|d| d.line())
        .collect();
    assert_eq!(
        lines,
        [
            "warning READING (/.gitignore): '/.gitignore' could not be read: it is encrypted, and \
          this reader takes no password; its value is null. Repair or unpack it: qua man READING"
        ]
    );
}
