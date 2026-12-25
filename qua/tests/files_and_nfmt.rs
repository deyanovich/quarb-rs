//! Three things the user ruled on 2026-12-03, relayed by lang:
//!
//! - `nfmt(LOCALE?)`: a number to a text with its digits grouped,
//!   by threes with the underscore, or under a locale's marks.
//! - `file(PATH)`: the topic named as the content of a file, the
//!   record `%(path = PATH; content = TOPIC)`. It writes nothing.
//! - `--save NAME.tar.gz|.tgz|.tar|.zip` and `--save NAME/`: one
//!   file for each such record, in an archive or under a directory.
//!   Until 0.76.0 `--save site.tar.gz` wrote a SQLite database
//!   under that name.

use std::path::{Path, PathBuf};

const POEM: &str = "# The poem\n\nThree canticles.\n\n## The frame\n\nLast words.\n";

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-files-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("poem.md"), POEM).unwrap();
    dir
}

/// `qua` over the operands: success, standard output, standard
/// error, each trimmed.
fn qua(dir: &Path, operands: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(operands)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    )
}

fn one(query: &str) -> String {
    let d = std::env::temp_dir();
    let (ok, out, err) = qua(&d, &[query]);
    assert!(ok, "{query}: {err}");
    assert_eq!(err, "", "{query}");
    out
}

fn refused(dir: &Path, operands: &[&str]) -> String {
    let (ok, out, err) = qua(dir, operands);
    assert!(!ok && out.is_empty(), "{operands:?}: {out}");
    err
}

#[test]
fn nfmt_groups_by_threes_with_the_underscore() {
    assert_eq!(one("= 123456 | nfmt"), "123_456");
    assert_eq!(one("= 1234 | nfmt"), "1_234");
    assert_eq!(one("= 999 | nfmt"), "999");
    // the sign and the fraction are kept
    assert_eq!(one("= -1234567.891 | nfmt"), "-1_234_567.891");
    assert_eq!(one("= 0.000123 | nfmt"), "0.000123");
    // an exponent form is left as it is
    assert_eq!(one("= 1e21 | nfmt"), "1e+21");
    // a text that reads as a number is formatted as that number
    assert_eq!(one("= '1234567' | nfmt"), "1_234_567");
    // a list item by item, null on null
    assert_eq!(
        one("= @(1234; 5678901) | nfmt"),
        r#"@("1_234"; "5_678_901")"#
    );
    assert_eq!(one("= null | nfmt"), "null");
    // a quantity keeps its unit as written
    assert_eq!(one("= 1234567.5_km | nfmt"), "1_234_567.5_km");
}

#[test]
fn nfmt_under_a_locale_writes_its_marks() {
    assert_eq!(one("= 123456 | nfmt(de)"), "123.456");
    assert_eq!(one("= 1234567.5 | nfmt(en)"), "1,234,567.5");
    // French: the narrow no-break space and the decimal comma
    assert_eq!(one("= 1234567.5 | nfmt(fr)"), "1\u{202f}234\u{202f}567,5");
    assert_eq!(one("= 1234567 | nfmt('de-CH')"), "1'234'567");
    // CLDR's minimum, as --grouping prints: Spanish groups from
    // five digits
    assert_eq!(one("= 1234 | nfmt(es)"), "1234");
    assert_eq!(one("= 12345 | nfmt(es)"), "12.345");
    // C is the canonical digits
    assert_eq!(one("= 1234567 | nfmt(C)"), "1234567");
    assert_eq!(one("= 1234567.5_km | nfmt(de)"), "1.234.567,5_km");
    // what a locale writes, `number` of that locale reads back
    assert_eq!(one("= 1234567.5 | nfmt(de) | number(de)"), "1234567.5");
}

#[test]
fn nfmt_says_what_it_cannot_do() {
    let d = std::env::temp_dir();
    // a locale no table covers is refused, as dfmt refuses one
    assert_eq!(
        refused(&d, &["= 1234567 | nfmt(xx)"]),
        "error REFUSED (query): refused: nfmt: no number format for locale \"xx\" (shipped: \
         en, zh, es, ar, pt, ru, ja, de, fr, tr, it, hr)"
    );
    // a topic with no numeric reading is null, with the library's
    // warning
    let (ok, out, err) = qua(&d, &["= 'abc' | nfmt"]);
    assert!(ok, "{err}");
    assert_eq!(out, "null");
    assert_eq!(
        err,
        "warning NOT_NUMERIC (pipeline): nfmt takes a number or a quantity: 1 value is of \
         another kind (text \"abc\") and answers null"
    );
}

#[test]
fn file_names_the_topic_as_a_files_content() {
    assert_eq!(
        one("= 'Nel mezzo' | file('inferno/canto-1.txt')"),
        r#"%(path = "inferno/canto-1.txt"; content = "Nel mezzo")"#
    );
    // null on null: no record
    assert_eq!(one("= null | file('n.txt')"), "null");
    let d = fixture("file");
    // the path is read on the thread, and a pipe in it stands in
    // its own parentheses as in every operand
    let (ok, out, err) = qua(
        &d,
        &[
            "//section | markdown | file((::lemma | slug('-')) ++ '.md') | :path",
            "text:poem.md",
        ],
    );
    assert!(ok && err.is_empty(), "{err}");
    assert_eq!(out, "the-poem.md\nthe-frame.md");
    // a thread on a node with nothing projected reads no value
    let (ok, out, err) = qua(&d, &["//section[1] | file('x.md')", "text:poem.md"]);
    assert!(ok, "{err}");
    assert_eq!(out, "null");
    assert!(
        err.starts_with("warning NOT_A_VALUE (pipeline): 'file(\"x.md\")' reads a value"),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn file_refuses_what_is_no_content_and_no_path() {
    let d = std::env::temp_dir();
    for (query, why) in [
        (
            "= 42 | file('n.txt')",
            "file: the content of \"n.txt\" is a number: a file's content is a text or bytes",
        ),
        (
            "= @('a'; 'b') | file('l.txt')",
            "file: the content of \"l.txt\" is a list: a file's content is a text or bytes",
        ),
        ("= 'x' | file", "file: takes the file's path: file(PATH)"),
        (
            "= 'x' | file('')",
            "file: the path is empty: file(PATH) names the file",
        ),
        (
            "= 'x' | file(null)",
            "file: the path is null: file(PATH) names the file",
        ),
        (
            "= 'x' | file(42)",
            "file: the path must be text, not a number",
        ),
    ] {
        assert_eq!(
            refused(&d, &[query]),
            format!("error REFUSED (query): refused: {why}"),
            "{query}"
        );
    }
}

const SECTIONS: &str = "//section | markdown | file((::lemma | slug('-')) ++ '.md')";

/// The members of an archive `qua` wrote, read back by `qua`: the
/// archive adapter's files, each with its text.
fn members(dir: &Path, name: &str) -> String {
    let (ok, out, err) = qua(dir, &["//*<file> | %(:name; text = ::)", name]);
    assert!(ok && err.is_empty(), "{name}: {err}");
    out
}

#[test]
fn save_writes_an_archive_of_the_files() {
    let d = fixture("archive");
    // (the tool prints a text of several lines as it is)
    let want = "%(name = \"the-poem.md\"; text = \"# The poem\n\nThree canticles.\n\n\
                ## The frame\n\nLast words.\")\n\
                %(name = \"the-frame.md\"; text = \"## The frame\n\nLast words.\")";
    for name in ["site.tar.gz", "site.tgz", "site.tar", "site.zip"] {
        let (ok, out, err) = qua(&d, &["--save", name, SECTIONS, "text:poem.md"]);
        assert!(ok, "{name}: {err}");
        assert_eq!(out, "", "{name}");
        assert_eq!(err, format!("saved 2 file(s) to {name}"));
        assert_eq!(members(&d, name), want, "{name}");
    }
    // it refuses to overwrite, as --save does for a .json file
    assert_eq!(
        refused(&d, &["--save", "site.zip", SECTIONS, "text:poem.md"]),
        "error REFUSED (save): refused: site.zip already exists: --overwrite replaces it"
    );
    // a reproducible run stamps the epoch: the same bytes twice
    for name in ["a.tar.gz", "b.tar.gz"] {
        let (ok, _, err) = qua(
            &d,
            &["--reproducible", "--save", name, SECTIONS, "text:poem.md"],
        );
        assert!(ok, "{err}");
    }
    assert_eq!(
        std::fs::read(d.join("a.tar.gz")).unwrap(),
        std::fs::read(d.join("b.tar.gz")).unwrap()
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn save_writes_a_directory_of_the_files() {
    let d = fixture("directory");
    let (ok, _, err) = qua(
        &d,
        &[
            "--save",
            "out/",
            "//section | markdown | file('pages/' ++ (::lemma | slug('-')) ++ '.md')",
            "text:poem.md",
        ],
    );
    assert!(ok, "{err}");
    assert_eq!(err, "saved 2 file(s) to out/");
    assert_eq!(
        std::fs::read_to_string(d.join("out/pages/the-frame.md")).unwrap(),
        "## The frame\n\nLast words."
    );
    assert!(d.join("out/pages/the-poem.md").is_file());
    // the directory is made by the save: one that exists is refused
    assert_eq!(
        refused(&d, &["--save", "out/", SECTIONS, "text:poem.md"]),
        "error REFUSED (save): refused: out/ is a directory, and a directory is never replaced: \
         --overwrite replaces a file, an archive or a table; take the directory away to save \
         there"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A hand-built record is a file as `file`'s is, by its two names
/// in either order; base64 is decoded where the record says so.
#[test]
fn save_takes_a_record_by_its_names() {
    let d = fixture("names");
    let (ok, _, err) = qua(
        &d,
        &[
            "--save",
            "hand.tar",
            "//section | %(content = ::lemma; path = (::lemma | slug('-')) ++ '.txt')",
            "text:poem.md",
        ],
    );
    assert!(ok, "{err}");
    assert_eq!(err, "saved 2 file(s) to hand.tar");
    assert_eq!(
        members(&d, "hand.tar"),
        "%(name = \"the-poem.txt\"; text = \"The poem\")\n\
         %(name = \"the-frame.txt\"; text = \"The frame\")"
    );
    let (ok, _, err) = qua(
        &d,
        &[
            "--save",
            "seal.zip",
            "//section[1] | %(path = 'seal.txt'; content = 'T2R5c3NleQ=='; encoding = 'base64')",
            "text:poem.md",
        ],
    );
    assert!(ok, "{err}");
    assert_eq!(
        members(&d, "seal.zip"),
        "%(name = \"seal.txt\"; text = \"Odyssey\")"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// What is no file is refused before anything is written.
#[test]
fn save_refuses_what_is_no_file() {
    let d = fixture("refusals");
    for (query, why) in [
        (
            "//section::lemma",
            "result 1 is a text: a file is a record with the fields 'path' and 'content' \
             ('| file(PATH)' makes one)",
        ),
        (
            "//section | :: | file('../' ++ ::lemma)",
            "result 1: the path \"../The poem\" holds '..': a file is written under the \
             archive or the directory",
        ),
        (
            "//section | :: | file('/tmp/' ++ ::lemma)",
            "result 1: the path \"/tmp/The poem\" is absolute: a file is written under the \
             archive or the directory",
        ),
        (
            "//section | :: | file('same.md')",
            "results 1 and 2 name the same file \"same.md\"",
        ),
        (
            "//section | :: | %(path = ::lemma)",
            "result 1 (\"The poem\") is a record without the field 'content': a file is a \
             record with the fields 'path' and 'content' ('| file(PATH)' makes one)",
        ),
    ] {
        for name in ["no.zip", "no/"] {
            assert_eq!(
                refused(&d, &["--save", name, query, "text:poem.md"]),
                format!("error REFUSED (save): refused: --save {name}: {why}"),
                "{query}"
            );
            assert!(!d.join(name).exists(), "{name} was written for {query}");
        }
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// The names that are no archive's and no directory's keep what they
/// had: `.json` a JSON array, another name a SQLite table.
#[test]
fn save_keeps_its_other_names() {
    let d = fixture("others");
    let (ok, _, err) = qua(&d, &["--save", "rows.json", SECTIONS, "text:poem.md"]);
    assert!(ok, "{err}");
    assert_eq!(err, "saved 2 row(s) to rows.json");
    let (ok, _, err) = qua(&d, &["--save", "rows.db", SECTIONS, "text:poem.md"]);
    assert!(ok, "{err}");
    assert_eq!(err, "saved 2 row(s) to rows.db");
    assert_eq!(
        &std::fs::read(d.join("rows.db")).unwrap()[..15],
        b"SQLite format 3"
    );
    let _ = std::fs::remove_dir_all(&d);
}
