//! Three small defects recorded on 2026-12-22 and mended together:
//! a directory that took a file's class from its name, a list under
//! a calendar offset that was left as it was, and a workbook that
//! could not be opened and was not named.
//!
//! Every text held here is what the tool printed when the mend was
//! built.

use std::path::{Path, PathBuf};

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-defects-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Standard output without its last line end, standard error
/// trimmed, and whether the run succeeded.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .env_remove("QUARB_TRACK")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

/// The answer of a run that said nothing.
fn quiet(dir: &Path, args: &[&str]) -> String {
    let (out, err, good) = qua(dir, args);
    assert!(good, "{args:?}: {err}");
    assert_eq!(err, "", "{args:?}");
    out
}

/// A directory's name gives it nothing: the class and the ending
/// are a file's. A directory named by a host, `www.example.org`,
/// bore `text`, `.org` being Org's ending, and `//*<text>` gathered
/// it among the text files; in an archive alike.
#[test]
fn a_directory_takes_no_class_from_its_name() {
    let d = scratch("dir");
    std::fs::create_dir_all(d.join("top/www.example.org")).unwrap();
    std::fs::create_dir_all(d.join("top/plain")).unwrap();
    std::fs::write(d.join("top/www.example.org/index.html"), "<p>Iliad</p>\n").unwrap();
    std::fs::write(d.join("top/notes.org"), "* Iliad\n").unwrap();
    let kinds = r#"/* | %(:name; kind = (:traits | join(" ")))"#;
    let listed = "%(name = \"notes.org\"; kind = \"file text org\")\n\
         %(name = \"plain\"; kind = \"dir\")\n\
         %(name = \"www.example.org\"; kind = \"dir\")";
    assert_eq!(quiet(&d, &[kinds, "top"]), listed);
    assert_eq!(
        quiet(&d, &["//*<text> | :name", "top"]),
        "notes.org\nindex.html"
    );
    // the same tree in an archive
    let tar = std::process::Command::new("tar")
        .current_dir(&d)
        .args(["-cf", "top.tar", "top"])
        .status()
        .unwrap();
    assert!(tar.success());
    assert_eq!(quiet(&d, &[&format!("/top{kinds}"), "top.tar"]), listed);
}

/// A list of instants or of periods under a calendar offset moves
/// item by item, as it does under a span and as a lone value does.
/// The list was left as it was, with no word.
#[test]
fn a_list_moves_under_a_calendar_offset() {
    let d = scratch("offset");
    let run = |q: &str| quiet(&d, &[q]);
    assert_eq!(
        run("= @(2025-01-01; 2025-02-01) + 1y"),
        "@(2026-01-01; 2026-02-01)"
    );
    assert_eq!(
        run("= 1y + @(2025-01-01; 2025-02-01)"),
        "@(2026-01-01; 2026-02-01)"
    );
    assert_eq!(
        run("= @(2025-01-01; 2025-02-01) - 1mo"),
        "@(2024-12-01; 2025-01-01)"
    );
    assert_eq!(run("= @(2025-10; 2025-11) + 1y"), "@(2026-10; 2026-11)");
    assert_eq!(run("= @(2025-10; 2025-11) - 1y"), "@(2024-10; 2024-11)");
    // a cell of another type stays, and a span moves as it did
    assert_eq!(run(r#"= @(2025-01-01; "a") + 1y"#), "@(2026-01-01; \"a\")");
    assert_eq!(
        run("= @(2025-01-01; 2025-02-01) + 1d"),
        "@(2025-01-02; 2025-02-02)"
    );
    // the other side, which was right
    assert_eq!(run("= 2025-10 + @(1y; 1mo)"), "@(2026-10; 2025-11)");
    // a table's column
    assert_eq!(
        run("= #(@(d); %(2025-01-01); %(2025-02-01)) + 1y"),
        "#(@(d);\n  %(2026-01-01);\n  %(2026-02-01))"
    );
}

/// A workbook that cannot be opened is named. Under a model's mount
/// the lines said "opening workbook" and the library's "I/O error",
/// neither the file nor the mount. (Its mount is named too, and the
/// line is told under its code, since the user's ruling L110 of
/// 2026-12-22: it was "Error: opening workbook nosuch.xlsx", a blank
/// line, "Caused by:" and the library's line.)
#[test]
fn a_workbook_that_cannot_be_opened_is_named() {
    let d = scratch("workbook");
    std::fs::write(d.join("lib.model"), "mount lib=nosuch.xlsx;\n").unwrap();
    let (out, err, good) = qua(&d, &["--model", "lib.model", "/lib/*"]);
    assert!(!good && out.is_empty(), "{out}");
    assert_eq!(
        err,
        "error SOURCE_NOT_OPENED (mount): mount 'lib=nosuch.xlsx': opening workbook \
         nosuch.xlsx: xlsx: Xlsx error: I/O error: No such file or directory (os error 2). \
         Check the source: qua man SOURCE_NOT_OPENED"
    );
}
