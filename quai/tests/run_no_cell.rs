//! `quai --run` on a file that holds no cell (the user's ruling of
//! 2026-12-16, IM19 under AS253): it ran nothing and said nothing.
use std::path::{Path, PathBuf};
use std::process::Command;

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quai-no-cell-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// What the file's run writes to each stream, and its status.
fn run(dir: &Path, text: &str, options: &[&str]) -> (String, String, Option<i32>) {
    std::fs::write(dir.join("shelf.quai"), text).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_quai"))
        .args(options)
        .args(["--run", "shelf.quai"])
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code(),
    )
}

const TOLD: &str = "warning NO_CELL (run): shelf.quai holds no cell, so nothing ran: a cell is a \
                    block of lines that are all indented by four spaces or a tab, with a blank \
                    line between it and any prose; a block in a ``` fence is prose\n";

#[test]
fn a_file_with_no_cell_says_so() {
    let dir = scratch("told");
    for text in [
        // nothing at all
        "",
        // the code in a fence
        "# Sums\n\n```\n= 1 + 1\n```\n",
        // indented, and directly under a line of prose
        "A sum:\n    = 1 + 1\n",
        // three spaces
        "A sum:\n\n   = 1 + 1\n",
        // prose alone
        "Sing, goddess, the anger of Achilles.\n",
    ] {
        assert_eq!(
            run(&dir, text, &[]),
            (String::new(), TOLD.to_string(), Some(0)),
            "{text:?}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_with_a_cell_runs_as_it_did() {
    let dir = scratch("cells");
    for text in ["    = 1 + 1\n", "A sum:\n\n\t= 1 + 1\n"] {
        let (said, told, status) = run(&dir, text, &[]);
        assert_eq!(said, "&1  = 1 + 1\n    2\n\n", "{text:?}");
        assert_eq!((told.as_str(), status), ("", Some(0)), "{text:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A notebook that `--run` names, and a definitions file, that
/// cannot be opened: SOURCE_NOT_OPENED at a site of its own (the
/// user's ruling of 2026-12-23 on L114, and lang's reading of it for
/// the notebook). Each printed with no code, as `Error: reading
/// FILE` and the cause under it.
#[test]
fn a_file_that_is_not_there_is_a_source_not_opened() {
    let dir = scratch("absent");
    std::fs::write(dir.join("d.json"), r#"{"a": 1}"#).unwrap();
    for (args, line) in [
        (
            ["--run", "nosuch.quai", "d.json"],
            "error SOURCE_NOT_OPENED (run): notebook 'nosuch.quai': No such file or directory (os \
             error 2). Check the source: man SOURCE_NOT_OPENED",
        ),
        (
            ["--defs", "nosuch.quarb", "d.json"],
            "error SOURCE_NOT_OPENED (defs): definitions 'nosuch.quarb': No such file or \
             directory (os error 2). Check the source: man SOURCE_NOT_OPENED",
        ),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_quai"))
            .args(args)
            .current_dir(&dir)
            .env("NO_COLOR", "1")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert!(!out.status.success(), "{args:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stderr).trim_end(),
            line,
            "{args:?}"
        );
    }
}
