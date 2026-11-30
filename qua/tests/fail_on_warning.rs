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
