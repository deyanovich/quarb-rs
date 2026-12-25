//! What a refusal says of an atrep or USFM source mounted with no
//! reading named. The plain door has the native atrep parser alone:
//! it told a `.usfm` file of a "missing dialektos declaration" in
//! `<memory>.atd`, a file nobody wrote, and a broken `.atd` of the
//! same `<memory>.atd` where the readings (`text:essay.atd`) name
//! the file (lang's finding of 2026-11-27; 0.74.0 said the same).
//! The refusals stand, what a plain USFM mount opens as is not
//! ruled; they name the file and the mounts that read it.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const MARK: &str = "\\id MRK\n\
    \\c 1\n\
    \\p\n\
    \\v 1 The beginning of the Good News of Jesus Christ, the Son of God.\n\
    \\v 2 As it is written in the prophets,\n\
    \\p\n\
    \\v 4 John came baptizing in the wilderness.\n";

fn dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-usfm-plain-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("mark.usfm"), MARK).unwrap();
    std::fs::write(dir.join("mark.sfm"), MARK).unwrap();
    std::fs::write(
        dir.join("iliad.atd"),
        "Sing, goddess, the wrath of Achilles.\n",
    )
    .unwrap();
    dir
}

/// A run: whether it answered, its answer on one line, what it said
/// beside it.
fn run(dir: &Path, args: &[&str], stdin: Option<&str>) -> (bool, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("QUARB_OFFLINE", "localhost")
        .current_dir(dir)
        .args(args)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if let Some(text) = stdin {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }
    let out = child.wait_with_output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .replace('\n', " "),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    )
}

const PARAGRAPHS: &str = "//paragraph @| count";

/// A USFM file with no reading named is refused in its own name,
/// and every mount the refusal offers reads the file.
#[test]
fn a_usfm_file_with_no_reading_is_told_the_mounts_that_read_it() {
    let d = dir("file");
    for (source, file) in [
        ("mark.usfm", "mark.usfm"),
        ("mark.sfm", "mark.sfm"),
        // a named mount goes through the same door
        ("m=mark.usfm", "mark.usfm"),
    ] {
        let (ok, _, err) = run(&d, &[PARAGRAPHS, source], None);
        assert!(!ok, "{source}");
        // (the mount names the file, and the words name it once)
        assert!(
            err.contains(&format!(
                "mount '{source}': a USFM file reads under a reading: text:{file}, lit:{file}, \
                 koine:{file} or corpus:{file}"
            )),
            "{source}: {err}"
        );
        for stray in [".atd", "dialektos", "atrep", "<memory>"] {
            assert!(!err.contains(stray), "{source} speaks of {stray}: {err}");
        }
    }
    for reading in ["text", "lit", "koine", "corpus"] {
        for file in ["mark.usfm", "mark.sfm"] {
            let source = format!("{reading}:{file}");
            let (ok, answer, err) = run(&d, &[PARAGRAPHS, &source], None);
            assert!(ok, "{source}: {err}");
            // (as the tool counts them: `mrk` of the `\id` line,
            // then the two)
            assert_eq!(answer, "3", "{source}");
        }
    }
}

/// USFM on standard input under `--format usfm`: the same, with the
/// two mounts that read standard input.
#[test]
fn usfm_on_standard_input_is_told_the_mounts_that_read_it() {
    let d = dir("stdin");
    for notation in ["usfm", "sfm"] {
        let (ok, _, err) = run(&d, &["--format", notation, PARAGRAPHS], Some(MARK));
        assert!(!ok, "{notation}");
        assert!(
            err.contains(&format!(
                "--format {notation}: USFM on standard input reads under a reading: \
                 lit:-?format=usfm or koine:-?format=usfm"
            )),
            "{notation}: {err}"
        );
        for stray in [".atd", "dialektos", "<memory>"] {
            assert!(!err.contains(stray), "{notation} speaks of {stray}: {err}");
        }
    }
    for source in ["lit:-?format=usfm", "koine:-?format=usfm"] {
        let (ok, answer, err) = run(&d, &[PARAGRAPHS, source], Some(MARK));
        assert!(ok, "{source}: {err}");
        assert_eq!(answer, "3", "{source}");
    }
}

/// Scripture in USFM under a name that does not say so reads under
/// `?format=usfm` in every text reading: `lit:` and `koine:` took the
/// option, `text:` refused it ("names no notation") and `corpus:` too
/// ("is not a treebank format"). The user's word of 2026-11-27, to
/// lang's "text: and corpus: learn ?format=usfm as the other two have
/// it".
#[test]
fn usfm_under_another_name_reads_by_the_format_option() {
    let d = dir("format");
    std::fs::write(d.join("mark.txt"), MARK).unwrap();
    for reading in ["text", "corpus", "lit", "koine"] {
        let source = format!("{reading}:mark.txt?format=usfm");
        let (ok, answer, err) = run(&d, &[PARAGRAPHS, &source], None);
        assert!(ok, "{source}: {err}");
        assert_eq!(answer, "3", "{source}");
    }
    // (`sfm`, the other extension, names it too where the reading
    // takes it: `koine:` did, and the two that learn the option do;
    // `lit:` takes `usfm` alone, as before)
    for reading in ["text", "corpus", "koine"] {
        let source = format!("{reading}:mark.txt?format=sfm");
        let (ok, answer, err) = run(&d, &[PARAGRAPHS, &source], None);
        assert!(ok, "{source}: {err}");
        assert_eq!(answer, "3", "{source}");
    }
    // (with no option the file is plain text, its markers words)
    let (ok, answer, _) = run(&d, &["//paragraph @| count", "text:mark.txt"], None);
    assert!(ok);
    assert_eq!(answer, "1");
    // the corpus reading holds its tokens
    let (ok, answer, err) = run(
        &d,
        &[
            r#"//token[::lower = "john"] @| count"#,
            "corpus:mark.txt?format=usfm",
        ],
        None,
    );
    assert!(ok, "{err}");
    assert_eq!(answer, "1");
    // a format neither reading takes is refused, naming the two
    let (ok, _, err) = run(&d, &[PARAGRAPHS, "corpus:mark.txt?format=tei"], None);
    assert!(!ok);
    assert!(
        err.contains("format=tei names nothing this reading takes — format= takes conllu or usfm"),
        "{err}"
    );
}

/// `?scheme=` and `?milestones=inline` under each of the four text
/// readings (the user's rulings of 2026-11-27: "Let's add a
/// ?milestones=inline mount option that simply inserts them into the
/// plain text as "[jhn.3.16]"", and "Agreed with your readings" to
/// text: and koine: carrying both). `text:`, `corpus:` and `koine:`
/// refused `?scheme=` and kept no milestone; a milestone stands
/// outside the tree, so keeping it moves no `//` answer.
#[test]
fn a_scheme_and_its_marks_under_every_reading() {
    let d = dir("scheme");
    for reading in ["text", "koine", "corpus", "lit"] {
        let said = |query: &str, options: &str| {
            let source = format!("{reading}:mark.usfm{options}");
            let (ok, answer, err) = run(&d, &[query, &source], None);
            assert!(ok, "{query} {source}: {err}");
            assert_eq!(err, "", "{query} {source}");
            answer
        };
        // a scripture's markers are milestones with no option, their
        // scheme `usfm` where the mount names none (the user's
        // rulings of 2026-11-27: "Agreed with all three
        // recommendations", and of the name, "it must have some kind
        // of scheme name"; they were none without `?scheme=`). A
        // scheme holds its milestones outside the tree, each named by
        // its value.
        assert_eq!(
            said("*//usfm/*::value", ""),
            "mrk.1 mrk.1.1 mrk.1.2 mrk.1.4",
            "{reading}"
        );
        assert_eq!(said("*//*<scheme> | :name", ""), "usfm", "{reading}");
        assert_eq!(
            said("//paragraph[2]::milestone", ""),
            "mrk.1.1",
            "{reading}"
        );
        assert_eq!(
            said("*//*<milestone> @| count", "?scheme=web"),
            "4",
            "{reading}"
        );
        assert_eq!(
            said("*//*<scheme> | :name", "?scheme=web"),
            "web",
            "{reading}"
        );
        assert_eq!(
            said("*//web/*::value", "?scheme=web"),
            "mrk.1 mrk.1.1 mrk.1.2 mrk.1.4",
            "{reading}"
        );
        assert_eq!(
            said("//milestone @| count", "?scheme=web"),
            "0",
            "{reading}"
        );
        assert_eq!(said("*//*<web> @| count", "?scheme=web"), "4", "{reading}");
        assert_eq!(
            said("//paragraph[2]::milestone", "?scheme=web"),
            "mrk.1.1",
            "{reading}"
        );
        // the prose holds no mark of them unless the mount asks
        assert_eq!(
            said("//paragraph[3]::", "?scheme=web"),
            "John came baptizing in the wilderness.",
            "{reading}"
        );
        assert_eq!(
            said("//paragraph::", "?scheme=web&milestones=inline"),
            "mrk [mrk.1] [mrk.1.1] The beginning of the Good News of Jesus Christ, the Son of \
             God. [mrk.1.2] As it is written in the prophets, [mrk.1.4] John came baptizing in \
             the wilderness.",
            "{reading}"
        );
        // the option alone writes them (it wrote nothing: there were
        // no milestones to write)
        assert_eq!(
            said("//paragraph[3]::", "?milestones=inline"),
            "[mrk.1.4] John came baptizing in the wilderness.",
            "{reading}"
        );
        // another word is refused
        let source = format!("{reading}:mark.usfm?milestones=brackets");
        let (ok, _, err) = run(&d, &[PARAGRAPHS, &source], None);
        assert!(
            !ok && err.contains("milestones=brackets — milestones= takes inline"),
            "{source}: {err}"
        );
    }
    // with tokens: the milestone in force and the edge to the word
    // it stands at; the marks written are prose
    let (ok, answer, err) = run(
        &d,
        &[
            r#"//token[:: = "John"] | %(::milestone; here = (<-milestone<web>::value); ::cite)"#,
            "corpus:mark.usfm?scheme=web",
        ],
        None,
    );
    assert!(ok, "{err}");
    assert_eq!(
        answer,
        r#"%(milestone = "mrk.1.4"; here = "mrk.1.4"; cite = @())"#
    );
    let (ok, answer, err) = run(
        &d,
        &[
            r#"//paragraph[3]//token | :: @| join(" ")"#,
            "corpus:mark.usfm?scheme=web&milestones=inline",
        ],
        None,
    );
    assert!(ok, "{err}");
    assert_eq!(
        answer,
        "[ mrk . 1.4 ] John came baptizing in the wilderness ."
    );
    // one mount's options are not the next mount's
    let (ok, answer, err) = run(
        &d,
        &[
            "/b//paragraph[3]::",
            "a=text:mark.usfm?scheme=web&milestones=inline",
            "b=koine:mark.usfm",
        ],
        None,
    );
    assert!(ok, "{err}");
    assert_eq!(answer, "John came baptizing in the wilderness.");
    // the edge, `milestone` under every scheme, with no option
    let (ok, answer, err) = run(
        &d,
        &[
            r#"//token[:: = "John"] | %(::milestone; here = (<-milestone::value))"#,
            "corpus:mark.usfm",
        ],
        None,
    );
    assert!(ok, "{err}");
    assert_eq!(answer, r#"%(milestone = "mrk.1.4"; here = "mrk.1.4")"#);
}

/// A file that is no atrep document is refused in its own name, at
/// the place the parser stopped, as under a reading.
#[test]
fn a_broken_atrep_file_is_named_in_its_refusal() {
    let d = dir("atd");
    for source in ["iliad.atd", "m=iliad.atd", "text:iliad.atd"] {
        let (ok, _, err) = run(&d, &[PARAGRAPHS, source], None);
        assert!(!ok, "{source}");
        assert!(
            err.contains("reading iliad.atd as an atrep document"),
            "{source}: {err}"
        );
        assert!(
            err.contains("iliad.atd:1:1: missing dialektos declaration"),
            "{source}: {err}"
        );
        assert!(!err.contains("<memory>"), "{source}: {err}");
    }
}

/// Two milestones at one token both answer the later (Readings,
/// Citation coordinates: "A milestone answers the coordinate in
/// force at its own place, so where two stand at one token, a page
/// and its first section, both answer the later of the two"). A
/// chapter mark and its first verse stand at one token, the one the
/// edge of each leads to, and the chapter mark answered itself: it
/// is kept at the end of the block before, and read the table at
/// that byte. (The review of 2026-12-17, text W10.)
#[test]
fn a_chapter_mark_answers_the_verse_it_stands_with() {
    let dir = dir("one-token");
    for reading in ["lit", "text", "corpus"] {
        let (ok, out, err) = run(
            &dir,
            &[
                r#"^\*/*<milestone> | %(v = ::value; m = ::milestone)"#,
                &format!("{reading}:mark.usfm"),
            ],
            None,
        );
        assert!(ok, "{reading}: {err}");
        assert_eq!(err, "", "{reading}");
        assert_eq!(
            out,
            r#"%(v = "mrk.1"; m = "mrk.1.1") %(v = "mrk.1.1"; m = "mrk.1.1") %(v = "mrk.1.2"; m = "mrk.1.2") %(v = "mrk.1.4"; m = "mrk.1.4")"#,
            "{reading}"
        );
    }
    // the token both stand at, and what it answers
    let (ok, out, err) = run(
        &dir,
        &[
            r#"^\*/*<chapter> | %(v = ::value; to = (->milestone::); m = ::milestone)"#,
            "lit:mark.usfm",
        ],
        None,
    );
    assert!(ok, "{err}");
    assert_eq!(out, r#"%(v = "mrk.1"; to = "The"; m = "mrk.1.1")"#);
    let (ok, out, _) = run(
        &dir,
        &[r#"//token[:: = "The"] | ::milestone"#, "lit:mark.usfm"],
        None,
    );
    assert!(ok);
    assert_eq!(out, "mrk.1.1");
}
