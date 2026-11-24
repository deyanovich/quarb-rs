//! The front ends of the review of 2026-11-23: what `qua` itself
//! does around a query. Each test is one finding, run on the program.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-frontends-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("elsewhere")).unwrap();
    std::fs::write(
        dir.join("works.json"),
        r#"{"works": [
  {"title": "Iliad", "author": "Homer", "books": 24},
  {"title": "Odyssey", "author": "Homer", "books": 24},
  {"title": "Histories", "author": "Herodotus", "books": 9},
  {"title": "Faust", "author": "Goethe", "books": 2}
]}"#,
    )
    .unwrap();
    std::fs::write(dir.join("more.json"), r#"{"more": true}"#).unwrap();
    std::fs::write(
        dir.join("defs.model"),
        "def &epics: /works/*[::author = \"Homer\"];\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("g.defs"),
        "def &goethe: /works/*[::author = \"Goethe\"];\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("two.model"),
        "mount lib: works.json;\nmount more: more.json;\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("proem.txt"),
        "Sing, goddess, the anger of Achilles.\n",
    )
    .unwrap();
    std::fs::write(dir.join("prefixed.model"), "mount p: lines:proem.txt;\n").unwrap();
    dir
}

/// Whether the run succeeded, stdout, and stderr.
fn run(dir: &Path, args: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env_remove("NO_COLOR")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout).unwrap().trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    )
}

/// The colour is set before any refusal can be raised: a
/// translator's refusal is painted under `--color=always` as a
/// query's is. It was set after the translators ran.
#[test]
fn the_colour_reaches_a_translators_refusal() {
    let d = fixture("colour");
    let (ok, _, err) = run(
        &d,
        &["--color=always", "--jq", "sort_by(.books)", "works.json"],
    );
    assert!(!ok);
    assert!(
        err.starts_with("\u{1b}[1;31merror\u{1b}[0m SORT_NOT_TRANSLATED"),
        "{err:?}"
    );
    let (_, _, err) = run(
        &d,
        &["--color=never", "--jq", "sort_by(.books)", "works.json"],
    );
    assert!(err.starts_with("error SORT_NOT_TRANSLATED"), "{err:?}");
}

/// `--expand-1` waits for a model's definitions as `--expand` does:
/// its guard did not ask for the model, and a model's fragment was
/// "unknown" to it.
#[test]
fn one_step_of_expansion_sees_a_models_definitions() {
    let d = fixture("expand1");
    let (ok, whole, err) = run(&d, &["--expand", "--model", "defs.model", "&epics::title"]);
    assert!(ok, "{err}");
    assert_eq!(whole, r#"/works/*[::author = "Homer"]::title"#);
    let (ok, step, err) = run(
        &d,
        &["--expand-1", "--model", "defs.model", "&epics::title"],
    );
    assert!(ok, "{err}");
    assert!(step.contains(r#"/works/*[::author = "Homer"]"#), "{step}");
}

/// A lenient translation's warning is told where the translation is
/// shown: `--expand` with no source returned before the notes were
/// told, and the difference from jq went unsaid exactly there.
#[test]
fn a_lenient_translations_warning_is_told_with_its_expansion() {
    let d = fixture("lenient");
    let args = ["--jq", "--lenient", "--expand", ".works | sort_by(.books)"];
    let (ok, out, err) = run(&d, &args);
    assert!(ok, "{err}");
    assert_eq!(out, "/works/* @| sort_by(/books::) | :: @| @");
    assert!(
        err.contains("warning LENIENT_TRANSLATION (jq): sort_by: a null key sorts last"),
        "{err}"
    );
}

/// A parse error's position is told in the query as it was written:
/// a definitions file, or a model's definitions, in front of the
/// query were counted into "(at character N)".
#[test]
fn a_parse_errors_position_is_in_the_query_as_written() {
    let d = fixture("position");
    let q = "/works/*::title | foo";
    let (_, _, alone) = run(&d, &[q, "works.json"]);
    assert!(alone.contains("(at character 19)"), "{alone}");
    let (_, _, with_defs) = run(&d, &["--defs", "g.defs", q, "works.json"]);
    assert!(with_defs.contains("(at character 19)"), "{with_defs}");
    let (_, _, with_model) = run(&d, &["--model", "defs.model", q, "works.json"]);
    assert!(with_model.contains("(at character 19)"), "{with_model}");
}

/// The hint of a word that names no command names the manual as the
/// reader opens it here, `qua man`: it was a literal `man`, which is
/// the session's.
#[test]
fn the_hint_names_the_manual_as_this_program_opens_it() {
    let d = fixture("hint");
    let (_, _, err) = run(&d, &["= 1 | frobnicate"]);
    assert!(
        err.contains("'frobnicate' is not a command ('qua man' lists the commands)"),
        "{err}"
    );
}

/// A model's mounts stand in the order the model states them, as a
/// session has them: they were taken first first and each put in
/// front, so the second mount answered before the first.
#[test]
fn a_models_mounts_stand_in_the_order_stated() {
    let d = fixture("order");
    let (ok, out, err) = run(&d, &["--model", "two.model", "/*"]);
    assert!(ok, "{err}");
    assert_eq!(out, "/lib/\n/more/");
}

/// A model's mount behind a reading prefix is the file beside the
/// model: `lines:proem.txt` was taken for a scheme and left as
/// written, so the model opened from its own directory only.
#[test]
fn a_mount_behind_a_reading_prefix_is_beside_the_model() {
    let d = fixture("prefix");
    let (ok, out, err) = run(
        &d.join("elsewhere"),
        &["--model", "../prefixed.model", "/p/* @| count"],
    );
    assert!(ok, "{err}");
    assert_eq!(out, "1");
}
