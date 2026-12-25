//! A run tracks where its values were read only where it is asked
//! (the user's ruling of 2026-12-05, D18): by the query itself, by
//! the door that exports provenance, or by the host. A run that asks
//! for nothing keeps no origin and makes no part, and answers as it
//! always did.
//!
//! `QUARB_TRACK=always` is how every run tracked until 0.78, and
//! `QUARB_TRACK=never` forces the pass's answer to no. The answers of
//! a query that reads no provenance are the same under each.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-tracking-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lib.csv"),
        "title,genre,pages\nThe Iliad,epic,560\nThe Odyssey,epic,430\nCandide,novel,130\n",
    )
    .unwrap();
    dir
}

/// Standard output trimmed, under a setting of the environment
/// (`None`: nothing set).
fn qua(dir: &Path, track: Option<&str>, args: &[&str]) -> String {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_qua"));
    command
        .env("QUARB_LOCALE", "C")
        .env_remove("QUARB_TRACK")
        .current_dir(dir)
        .arg("--reproducible")
        .args(args)
        .stdin(std::process::Stdio::null());
    if let Some(track) = track {
        command.env("QUARB_TRACK", track);
    }
    let out = command.output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{args:?}: {err}");
    assert_eq!(err, "", "{args:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// The query asks: a read of a value's provenance tracks, with
/// nothing set.
#[test]
fn a_query_that_reads_provenance_tracks() {
    let d = fixture("asks");
    assert_eq!(
        qua(&d, None, &["/row[2]::title | :%provenance:text", "lib.csv"]),
        "?lib:/row[2]::title"
    );
    assert_eq!(
        qua(
            &d,
            None,
            &[
                "/row | %(t = ::title; from = ::title:%provenance:text) @| @ | $_[3]:from",
                "lib.csv"
            ]
        ),
        "?lib:/row[3]::title"
    );
    // forced off, the same query has nothing to read
    assert_eq!(
        qua(
            &d,
            Some("never"),
            &["/row[2]::title | :%provenance:text", "lib.csv"]
        ),
        "null"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The door asks: the export is written with its provenance whatever
/// the environment forces for the pass.
#[test]
fn the_export_tracks() {
    let d = fixture("export");
    for track in [None, Some("never"), Some("always")] {
        let out = qua(&d, track, &["--kaiv", "/row[2]::title", "lib.csv"]);
        assert!(
            out.contains("?q#row-2\nvalue=The Odyssey"),
            "{track:?}: {out}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// A query that asks for nothing answers alike however the run
/// tracks: tracking is a matter of cost, never of the answer. The
/// table command's header for whole rows is decided by origins, and
/// the pass tracks for it.
#[test]
fn an_answer_does_not_depend_on_tracking() {
    let d = fixture("alike");
    for query in [
        "/row::title",
        "/row[::genre = \"epic\"] | %(t = ::title; p = ::pages)",
        "/row::pages @| sum",
        "/row @|{.::genre} %($.genre; n = count)",
        "/row | .t(::title) | %(a = $.t; b = ::pages) @| @ | $_[2]:a",
        "/row | % @| @ | #",
        "/row @| #",
        "/row[..2] | %(::title; ::pages) @| @ | #",
    ] {
        let plain = qua(&d, None, &[query, "lib.csv"]);
        assert_eq!(
            plain,
            qua(&d, Some("always"), &[query, "lib.csv"]),
            "{query}"
        );
    }
    // the header of whole rows holds with nothing set: the file's
    // columns in the file's order
    assert_eq!(
        qua(&d, None, &["/row[..2] | % @| @ | #", "lib.csv"]),
        "#(@(title; genre; pages);\n  %(\"The Iliad\"; \"epic\"; 560);\n  %(\"The Odyssey\"; \"epic\"; 430))"
    );
    let _ = std::fs::remove_dir_all(&d);
}
