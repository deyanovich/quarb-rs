//! `?include=PATTERN` on a directory mount (spec: Mounts; the user's
//! ruling of 2026-11-28, "agreed, ?include= for 0.76"): the directory
//! lists only the files the pattern names, under a plain directory,
//! `text:`, `corpus:`, `lit:` and `code:` alike. The pattern is
//! anchored at the mount's root, in the dialect of the ignore files;
//! it narrows what the walk lists and adds nothing to it; a directory
//! left with nothing is dropped; a pattern that names no file is
//! refused, and so is the option on a single file and on a directory
//! of treebank files; the plan counts the files the mount lists.
//! Held on the `qua` program. (Through 0.75 `?include=` was an
//! unknown option, and a shelf was narrowed in the query, where the
//! plan lost its price.)

use std::path::{Path, PathBuf};

/// The shelf: two novels' openings beside a README, a draft an
/// ignore file covers, a hidden file, a directory of letters, a directory
/// of scripts and an empty directory.
fn shelf(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("quarb-include-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    for sub in ["letters", "scripts", "empty"] {
        std::fs::create_dir_all(d.join(sub)).unwrap();
    }
    let write = |name: &str, text: &str| std::fs::write(d.join(name), text).unwrap();
    write(
        "karenina.txt",
        "Happy families are all alike.\n\nEverything was in confusion in the Oblonskys' house.\n",
    );
    write(
        "war.txt",
        "Well, Prince, so Genoa and Lucca are now just family estates of the Buonapartes.\n",
    );
    write("README.md", "# The shelf\n\nTwo novels.\n");
    write("scripts/run.sh", "echo hi\n");
    write("letters/kitty.txt", "My dear Kitty,\n\nYours.\n");
    write("letters/notes.md", "notes\n");
    write(".hidden.txt", "secret\n");
    write(".gitignore", "draft.txt\n");
    write("draft.txt", "a draft\n");
    d
}

/// One run of `qua` in `dir`: its output on one line, what it said
/// beside it, whether it answered.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("QUARB_OFFLINE", "localhost")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .replace('\n', " "),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

/// The answer of a run that answers and says nothing beside it.
fn quiet(dir: &Path, args: &[&str]) -> String {
    let (out, err, ran) = qua(dir, args);
    assert!(ran, "{args:?}: {err}");
    assert_eq!(err, "", "{args:?}");
    out
}

/// What a refused run says.
fn refused(dir: &Path, args: &[&str]) -> String {
    let (out, err, ran) = qua(dir, args);
    assert!(!ran, "{args:?} ran: {out}");
    err
}

/// A pattern that is no pattern is the mount string's own fault,
/// SYNTAX at the mount, wherever a reader would find it (lang's
/// reading of 2026-12-23): an empty one, and one that the dialect of
/// the ignore files does not take. Each was told as a source that
/// could not be opened, the directory's walk having refused it.
#[test]
fn a_pattern_that_is_no_pattern_is_the_mount_strings_fault() {
    let d = shelf("nopattern");
    assert_eq!(
        refused(&d, &["/* | :name", ".?include="]),
        "error SYNTAX (mount): parse error: include=: the option names the files a directory \
         mount lists, as in ?include=*.txt"
    );
    assert_eq!(
        refused(&d, &["/* | :name", ".?include={a,b"]),
        "error SYNTAX (mount): parse error: include={a,b: no pattern (error parsing glob \
         '/{a,b': unclosed alternate group; missing '}' (maybe escape '{' with '[{]'?))"
    );
    // (a pattern that the dialect takes and that names no file is
    // what the opening shows, as before)
    assert!(
        refused(&d, &["/* | :name", ".?include=nosuch*"])
            .starts_with("error SOURCE_NOT_OPENED (mount): mount '.?include=nosuch*': include=nosuch* names no file under . "),
    );
    assert_eq!(
        refused(&d, &["/* | :name", "text:.?include="]),
        "error SYNTAX (mount): parse error: include=: the option names the files a directory \
         mount lists, as in ?include=*.txt"
    );
}

#[test]
fn a_plain_directory_lists_the_files_the_pattern_names() {
    let d = shelf("plain");
    let names = |target: &str| quiet(&d, &["//* | :name", target]);
    // the whole directory, as before
    assert_eq!(
        names("."),
        "README.md empty karenina.txt letters kitty.txt notes.md scripts run.sh war.txt"
    );
    // anchored at the mount's root: the root's files
    assert_eq!(names(".?include=*.txt"), "karenina.txt war.txt");
    // one directory's, and every directory's
    assert_eq!(names(".?include=letters/*.txt"), "letters kitty.txt");
    assert_eq!(
        names(".?include=**/*.txt"),
        "karenina.txt letters kitty.txt war.txt"
    );
    // a directory named lists what is beneath it
    assert_eq!(names(".?include=letters"), "letters kitty.txt notes.md");
    // a class, and the one-character wildcard, which is the options'
    // own mark: the options open at the first `?` after the directory
    assert_eq!(names(".?include=[a-m]*.txt"), "karenina.txt");
    assert_eq!(names(".?include=?ar.txt"), "war.txt");
    // it narrows what the walk lists and adds nothing: the hidden
    // file and the ignored draft come in by the flags alone
    assert_eq!(
        quiet(
            &d,
            &["//* | :name", "--hidden", "--no-ignore", ".?include=*.txt"]
        ),
        ".hidden.txt draft.txt karenina.txt war.txt"
    );
    // with the grafted view too
    assert_eq!(
        quiet(&d, &["/* | :name", "--graft", ".?include=*.md"]),
        "README.md"
    );
}

#[test]
fn the_readings_list_the_same_files() {
    let d = shelf("readings");
    // text: the paragraphs of the files listed
    assert_eq!(quiet(&d, &["//paragraph @| count", "text:."]), "7");
    assert_eq!(
        quiet(&d, &["/* | :name", "text:.?include=*.txt"]),
        "karenina.txt war.txt"
    );
    assert_eq!(
        quiet(&d, &["//paragraph @| count", "text:.?include=*.txt"]),
        "3"
    );
    assert_eq!(
        quiet(&d, &["//paragraph @| count", "text:.?include=**/*.txt"]),
        "5"
    );
    // the reading's other options ride beside it, in either order
    assert_eq!(
        quiet(
            &d,
            &[
                "//paragraph @| count",
                "text:.?include=*.txt&encoding=utf-8"
            ]
        ),
        "3"
    );
    assert_eq!(
        quiet(
            &d,
            &[
                "//paragraph @| count",
                "text:.?encoding=utf-8&include=**/*.txt"
            ]
        ),
        "5"
    );
    // corpus: and lit:, where the directory's other options ride to
    // every document and the pattern stays the directory's
    assert_eq!(
        quiet(&d, &["/* | :name", "corpus:.?include=*.txt"]),
        "karenina.txt war.txt"
    );
    assert_eq!(
        quiet(&d, &["//token @| count", "corpus:.?include=letters/*.txt"]),
        "6"
    );
    assert_eq!(
        quiet(&d, &["/* | :name", "lit:.?include=*.txt"]),
        "karenina.txt war.txt"
    );
    // code: is a directory mount like the rest
    assert_eq!(
        quiet(&d, &["//* | :name", "code:.?include=scripts/*"]),
        "scripts run.sh"
    );
}

#[test]
fn a_pattern_that_names_no_file_is_refused() {
    let d = shelf("none");
    for target in [".?include=*.pdf", "text:.?include=*.pdf"] {
        let e = refused(&d, &["/* | :name", target]);
        assert!(
            e.contains("include=*.pdf names no file under ."),
            "{target}: {e}"
        );
    }
    // a directory alone is no file
    let e = refused(&d, &["/* | :name", ".?include=empty"]);
    assert!(e.contains("include=empty names no file under ."), "{e}");
    // an empty pattern, and the option written twice
    let e = refused(&d, &["/* | :name", ".?include="]);
    assert!(
        e.contains("include=: the option names the files a directory mount lists"),
        "{e}"
    );
    for target in [
        ".?include=*.txt&include=*.md",
        "text:.?include=*.txt&include=*.md",
        "corpus:.?include=*.txt&include=*.md",
    ] {
        let e = refused(&d, &["/* | :name", target]);
        assert!(e.contains("include= is given once"), "{target}: {e}");
    }
}

#[test]
fn the_option_is_a_directory_s() {
    let d = shelf("file");
    // on a single file, plain or under a reading
    for target in [
        "karenina.txt?include=*.txt",
        "text:karenina.txt?include=*.txt",
        "corpus:karenina.txt?include=*.txt",
        "lit:karenina.txt?include=*.txt",
    ] {
        let e = refused(&d, &["/* | :name", target]);
        assert_eq!(
            e,
            format!(
                "error SYNTAX (mount): parse error: {target}: include= names the files a \
                 directory mount lists, as in text:DIR?include=*.txt; this target is a single \
                 file, an archive, or a directory read as one document (treebank files), and \
                 the option chooses nothing there"
            ),
            "{target}"
        );
    }
    // on a directory of treebank files, which a reading reads as one
    // document; the plain mount of that directory lists its files, and
    // takes the pattern
    std::fs::create_dir_all(d.join("tb")).unwrap();
    let block = "# sent_id = 1\n# text = Tom ran.\n1\tTom\tTom\tPROPN\t_\t_\t2\tnsubj\t_\t_\n\
                 2\tran\trun\tVERB\t_\t_\t0\troot\t_\tSpaceAfter=No\n\
                 3\t.\t.\tPUNCT\t_\t_\t2\tpunct\t_\t_\n\n";
    std::fs::write(d.join("tb/one.conllu"), block).unwrap();
    std::fs::write(d.join("tb/two.conllu"), block).unwrap();
    assert_eq!(quiet(&d, &["//sentence @| count", "text:tb"]), "2");
    for target in ["text:tb?include=one.conllu", "corpus:tb?include=one.conllu"] {
        let e = refused(&d, &["//sentence @| count", target]);
        assert!(
            e.starts_with(&format!(
                "error SYNTAX (mount): parse error: {target}: include= names the files a \
                 directory mount lists"
            )),
            "{target}: {e}"
        );
    }
    assert_eq!(
        quiet(&d, &["/* | :name", "tb?include=one.conllu"]),
        "one.conllu"
    );
}

#[test]
fn the_plan_counts_the_files_the_mount_lists() {
    let d = shelf("plan");
    // the plan's lower bound of nodes and its bytes, as printed
    let plan = |target: &str| -> (String, String) {
        let (out, err, ran) = qua(&d, &["--plan", "//* @| count", target]);
        assert!(ran, "{target}: {err}");
        let field = |name: &str| {
            out.split(' ')
                .find_map(|line| line.strip_prefix(name))
                .unwrap_or_else(|| panic!("{target}: no {name} in {out}"))
                .to_string()
        };
        (field("nodes-min="), field("bytes-max="))
    };
    assert_eq!(plan("text:."), ("9".to_string(), "227".to_string()));
    assert_eq!(
        plan("text:.?include=*.txt"),
        ("2".to_string(), "165".to_string())
    );
    assert_eq!(
        plan(".?include=**/*.txt"),
        ("4".to_string(), "188".to_string())
    );
    assert_eq!(
        plan(".?include=letters/*.txt"),
        ("2".to_string(), "23".to_string())
    );
    // so a budget the whole directory exceeds admits the files named
    let e = refused(&d, &["--budget", "nodes=3", "//* @| count", "text:."]);
    assert!(
        e.contains("the plan reaches at least 4 nodes; the budget allows 3"),
        "{e}"
    );
    assert_eq!(
        quiet(
            &d,
            &["--budget", "nodes=3", "/* @| count", "text:.?include=*.txt"]
        ),
        "2"
    );
}
