//! A switch that asks for a file is not passed over in silence (the
//! review of 2026-12-17, frontends B15). Beside a switch that prints
//! something else and stops, `--save FILE` wrote no file and the run
//! ended with status 0; `--prov-meta FILE` with no layer written
//! apart was ignored; a sidecar named as the layer's file or as the
//! saved result's was written over it; and a descriptor named as the
//! layer's file beside a save was written to, where `--prov-fd`
//! beside a save is refused.

use std::path::{Path, PathBuf};

const QUERY: &str = "/works/*[1] | %(::title; ::books)";

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-options-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("works.json"),
        r#"{"works":[{"title":"Iliad","books":24},{"title":"Odyssey","books":24}]}"#,
    )
    .unwrap();
    dir
}

/// The exit status, standard output and standard error.
fn qua(dir: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .env("HOME", dir)
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).trim_end().to_string(),
        String::from_utf8_lossy(&out.stderr).trim_end().to_string(),
    )
}

/// The names in the directory beside the fixture's own file.
fn written(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n != "works.json")
        .collect();
    names.sort();
    names
}

#[test]
fn a_save_beside_a_switch_that_stops_is_refused() {
    let d = fixture("save");
    for switch in ["--kaiv", "--plan", "--expand", "--expand-1"] {
        let (status, out, err) = qua(&d, &[switch, "--save", "out.json", QUERY, "works.json"]);
        assert_eq!((status, out.as_str()), (Some(2), ""), "{switch}: {err}");
        assert!(err.contains("cannot be used with"), "{switch}: {err}");
        assert!(written(&d).is_empty(), "{switch}: {:?}", written(&d));
    }
    // a plan runs nothing, and writes no layer
    let (status, out, err) = qua(&d, &["--plan", "--prov=layer.txt", QUERY, "works.json"]);
    assert_eq!((status, out.as_str()), (Some(2), ""), "{err}");
    assert!(err.contains("cannot be used with"), "{err}");
    assert!(written(&d).is_empty());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_sidecar_with_no_layer_written_apart_is_refused() {
    let d = fixture("meta");
    for args in [
        vec!["--prov-meta", "m.json", QUERY, "works.json"],
        vec!["--prov", "--prov-meta", "m.json", QUERY, "works.json"],
        vec![
            "--save",
            "out.json",
            "--prov-meta",
            "m.json",
            QUERY,
            "works.json",
        ],
    ] {
        let (status, out, err) = qua(&d, &args);
        assert_eq!((status, out.as_str()), (Some(1), ""), "{args:?}: {err}");
        assert!(
            err.starts_with(
                "Error: --prov-meta names the file of the table of mounts and the run's settings"
            ),
            "{args:?}: {err}"
        );
        assert!(written(&d).is_empty(), "{args:?}: {:?}", written(&d));
    }
    // beside a provenance layer written apart it is written
    let (status, _, err) = qua(
        &d,
        &[
            "--prov=layer.txt",
            "--prov-meta",
            "m.json",
            QUERY,
            "works.json",
        ],
    );
    assert_eq!(status, Some(0), "{err}");
    assert_eq!(written(&d), ["layer.txt", "m.json"]);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_sidecar_is_not_written_over_the_layer_or_the_answer() {
    let d = fixture("over");
    for (args, what) in [
        (
            vec!["--prov=d.txt", "--prov-meta", "d.txt", QUERY, "works.json"],
            "the provenance layer's own",
        ),
        (
            vec![
                "--save",
                "d.json",
                "--prov",
                "--prov-meta",
                "d.json",
                QUERY,
                "works.json",
            ],
            "the saved result's",
        ),
        (
            vec![
                "--save",
                "d.json",
                "--prov",
                "--prov-meta",
                "d.prov.json",
                QUERY,
                "works.json",
            ],
            "the provenance layer's own",
        ),
    ] {
        let (status, out, err) = qua(&d, &args);
        assert_eq!((status, out.as_str()), (Some(1), ""), "{args:?}: {err}");
        assert!(
            err.contains(&format!(
                "the file is {what}: name another for the table of mounts"
            )),
            "{args:?}: {err}"
        );
        assert!(written(&d).is_empty(), "{args:?}: {:?}", written(&d));
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_descriptor_is_no_layers_file_beside_a_save() {
    let d = fixture("descriptor");
    // a descriptor the caller opened: the layer was written through
    // it as a SQLite file, where `--prov-fd=3 --save` is refused
    let script = format!(
        "exec '{}' --prov=/dev/fd/3 --save out.json '{QUERY}' works.json 3>layer.out",
        env!("CARGO_BIN_EXE_qua")
    );
    let out = std::process::Command::new("sh")
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .env("HOME", &d)
        .current_dir(&d)
        .args(["-c", &script])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(out.stdout.is_empty());
    assert!(err.contains("this name is a descriptor's"), "{err}");
    // (the shell made the redirection's file; the run wrote nothing)
    assert_eq!(written(&d), ["layer.out"]);
    assert_eq!(std::fs::read(d.join("layer.out")).unwrap(), b"");
    // one that is not open, and the run's own three, are refused
    // before anything is written too
    for name in ["/dev/fd/9", "/proc/self/fd/9", "/dev/stdout"] {
        let layer = format!("--prov={name}");
        let (status, out, err) = qua(&d, &[&layer, "--save", "out.json", QUERY, "works.json"]);
        assert_eq!((status, out.as_str()), (Some(1), ""), "{name}: {err}");
        assert_eq!(written(&d), ["layer.out"], "{name}");
    }
    let _ = std::fs::remove_dir_all(&d);
}
