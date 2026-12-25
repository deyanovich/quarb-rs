//! `--fail-on-warning` (the user's ruling of 2026-11-25: a switch on
//! the reference tool that makes a warning a failing exit status).
//! The answer is printed whole and the warnings beside it, as
//! without the switch; the status alone says there were some: 3,
//! where 0 is an answer with none and 1 an error.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-failwarn-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("people.csv"), "name,age\nAda,36\nBo,\n").unwrap();
    dir
}

/// The exit status, stdout and stderr.
fn run(dir: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

#[test]
fn a_warning_is_a_failing_status_under_the_switch() {
    let d = fixture("status");
    let warned = "/row | ::agee";
    let line = "warning UNKNOWN_PROPERTY (/row): no property 'agee' on /row; its properties: \
                name, age. Spell it another way: qua man UNKNOWN_PROPERTY\n";
    // without the switch: the answer, the warning, status 0
    let plain = run(&d, &[warned, "people.csv"]);
    assert_eq!(
        plain,
        (Some(0), "null\nnull\n".to_string(), line.to_string())
    );
    // with it: the same answer and the same warning, status 3
    let (status, out, err) = run(&d, &["--fail-on-warning", warned, "people.csv"]);
    assert_eq!(
        (status, out.as_str(), err.as_str()),
        (Some(3), "null\nnull\n", line)
    );
    // a warning counts as raised whatever the level shows
    let (status, out, err) = run(
        &d,
        &[
            "--fail-on-warning",
            "--diagnostics=error",
            warned,
            "people.csv",
        ],
    );
    assert_eq!(
        (status, out.as_str(), err.as_str()),
        (Some(3), "null\nnull\n", "")
    );
    // an answer with no warning is status 0 under the switch, an
    // info beside it too
    let (status, out, err) = run(&d, &["--fail-on-warning", "/row | ::name", "people.csv"]);
    assert_eq!(
        (status, out.as_str(), err.as_str()),
        (Some(0), "Ada\nBo\n", "")
    );
    let (status, out, _) = run(
        &d,
        &["--fail-on-warning", "--info", "/row | ::name", "people.csv"],
    );
    assert_eq!((status, out.as_str()), (Some(0), "Ada\nBo\n"));
    // an error is an error: status 1, with the switch or without
    for args in [
        &["/row | nosuchcommand", "people.csv"][..],
        &["--fail-on-warning", "/row | nosuchcommand", "people.csv"][..],
    ] {
        let (status, out, err) = run(&d, args);
        assert_eq!((status, out.as_str()), (Some(1), ""), "{args:?}: {err}");
    }
    // the calculator of the same build takes the switch through the
    // same door: a value with no warning
    let (status, out, _) = run(&d, &["--fail-on-warning", "= 1 + 1"]);
    assert_eq!((status, out.as_str()), (Some(0), "2\n"));
    // a resident session's warnings are raised in another process
    let (status, _, err) = run(
        &d,
        &["--resident", "--fail-on-warning", warned, "people.csv"],
    );
    assert_eq!(status, Some(1), "{err}");
    assert!(
        err.contains("--resident does not combine with --fail-on-warning"),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A warning told where the tool answers without a run counts as one
/// raised: `--expand`, `--expand-1`, `--highlight` (the switch's
/// help: "End with status 3 where the run answered and raised a
/// warning", "whatever `--diagnostics` shows"). The notes were
/// printed there uncounted, so one command line ended with 0 or with
/// 3 by whether a file it does not read was named after the query
/// (the review of 2026-12-17, frontends W4).
#[test]
fn a_warning_told_without_a_run_is_a_failing_status_too() {
    let d = fixture("early");
    std::fs::write(d.join("works.json"), r#"{"works":[{"books":24}]}"#).unwrap();
    let lenient = [
        "--jq",
        "--lenient",
        "--fail-on-warning",
        "--expand",
        ".works | sort_by(.books)",
    ];
    // no file named: the translation, its warning, status 3
    let (status, out, err) = run(&d, &lenient);
    assert!(err.contains("warning LENIENT_TRANSLATION (jq)"), "{err}");
    assert!(!out.is_empty());
    assert_eq!(status, Some(3), "{err}");
    // the same lines and the same status with the file named
    let mut named = lenient.to_vec();
    named.push("works.json");
    assert_eq!(run(&d, &named), (status, out.clone(), err.clone()));
    // without the switch: status 0, the same lines
    let plain: Vec<&str> = lenient
        .iter()
        .copied()
        .filter(|a| *a != "--fail-on-warning")
        .collect();
    assert_eq!(run(&d, &plain), (Some(0), out, err));
    // the level shown does not decide it
    let mut quiet = lenient.to_vec();
    quiet.push("--diagnostics=error");
    let (status, _, err) = run(&d, &quiet);
    assert!(!err.contains("warning"), "{err}");
    assert_eq!(status, Some(3), "{err}");
    // the highlighted query
    let (status, _, err) = run(
        &d,
        &[
            "--jq",
            "--lenient",
            "--fail-on-warning",
            "--highlight",
            ".works | sort_by(.books)",
        ],
    );
    assert!(err.contains("warning LENIENT_TRANSLATION (jq)"), "{err}");
    assert_eq!(status, Some(3), "{err}");
    // an expansion that raises nothing ends with 0
    let (status, out, err) = run(&d, &["--fail-on-warning", "--expand", "= 1"]);
    assert_eq!((status, out.as_str(), err.as_str()), (Some(0), "= 1\n", ""));
    let _ = std::fs::remove_dir_all(&d);
}
