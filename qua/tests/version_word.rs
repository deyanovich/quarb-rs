//! The root word `version` (ruling 2026-11-21): `qua version`, taken
//! where `man` is taken and outside the language. Its first line is
//! what `--version` prints; a dev build says its commit; the lines
//! after say what is compiled in.

fn run(args: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout)
            .unwrap()
            .trim_end()
            .to_string(),
        String::from_utf8(out.stderr)
            .unwrap()
            .trim_end()
            .to_string(),
    )
}

#[test]
fn the_first_line_is_what_the_flag_prints() {
    let (ok, flag, _) = run(&["--version"]);
    assert!(ok, "{flag}");
    let (ok, word, err) = run(&["version"]);
    assert!(ok, "{word}{err}");
    let mut lines = word.lines();
    assert_eq!(lines.next(), Some(flag.as_str()), "{word}");
    assert_eq!(flag, format!("qua {}", env!("CARGO_PKG_VERSION")));
}

/// A dev build was made at a commit and says which; a release build
/// has no such line. What is compiled in follows, a line each.
#[test]
fn a_dev_build_says_its_commit_and_every_build_what_it_has() {
    let (_, word, _) = run(&["version"]);
    let lines: Vec<&str> = word.lines().collect();
    let commit = lines.iter().find(|l| l.starts_with("commit "));
    if env!("CARGO_PKG_VERSION").ends_with("-dev") {
        // built in the repository: eight hexadecimal digits, and a
        // `+` after them where the tree had changes
        if let Some(line) = commit {
            let hash = line.trim_start_matches("commit ");
            let hash = hash.strip_suffix('+').unwrap_or(hash);
            assert!(
                hash.len() == 8 && hash.chars().all(|c| c.is_ascii_hexdigit()),
                "{line}"
            );
            assert_eq!(lines[1], *line, "the commit is the second line: {word}");
        }
    } else {
        assert!(commit.is_none(), "{word}");
    }
    assert!(lines.contains(&"adapters: all"), "{word}");
    assert!(
        lines.iter().any(|l| l.starts_with("Python libraries: ")),
        "{word}"
    );
}

/// The word is the tool's, not the language's: with anything after
/// it the arguments are a query and its inputs again, and no query
/// opens with a bare word.
#[test]
fn the_word_stands_alone() {
    let file = std::env::temp_dir().join(format!("qua-version-word-{}.json", std::process::id()));
    std::fs::write(&file, "{}").unwrap();
    let (ok, out, err) = run(&["version", file.to_str().unwrap()]);
    let _ = std::fs::remove_file(&file);
    assert!(!ok, "{out}");
    assert!(
        err.contains("SYNTAX") && err.contains("before 'version'"),
        "{err}"
    );
}
