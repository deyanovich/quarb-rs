//! `NAME=TARGET` on the command line and in a mount line: the left
//! side is a mount's name only where it is a plain one, and one a
//! bare path step spells (the user's ruling of 2026-12-01 on a
//! mount's name); anything else is a path as written.

use quarb_session::MountSpec;

#[test]
fn a_name_is_taken_where_a_bare_step_spells_it() {
    for (arg, name) in [
        ("grain=grain.csv", "grain"),
        ("ports-2026=p.json", "ports-2026"),
        ("a_b=f.csv", "a_b"),
        ("日本=f.csv", "日本"),
        ("1_000=f.csv", "1_000"),
    ] {
        let spec = MountSpec::parse(arg);
        assert_eq!(spec.name.as_deref(), Some(name), "{arg}");
    }
}

#[test]
fn a_left_side_no_bare_step_spells_is_no_name() {
    // an edge, a quantity, the marks alone: a step reads each as
    // something else, so the argument is a path as written
    for arg in ["a--b=f.csv", "5_km=f.csv", "_=f.csv", "-=f.csv", "__=f.csv"] {
        let spec = MountSpec::parse(arg);
        assert_eq!(spec.name, None, "{arg}");
        assert_eq!(spec.path.to_string_lossy(), arg);
    }
    // a slash is in no name
    assert_eq!(MountSpec::parse("a/b=f.csv").name, None);
    // a dot is (the command line took it for path text)
    assert_eq!(MountSpec::parse("a.b=f.csv").name.as_deref(), Some("a.b"));
}

/// A source that does not open is told under its code, the mount
/// named as it is written, its name with its target (the user's
/// ruling of 2026-12-22, L110: "agreed, (a)"): the engine's error,
/// which every host tells by its line. It was an error with no
/// code, "reading …" and the system's words under it.
#[test]
fn a_source_that_does_not_open_bears_its_code() {
    use quarb_session::{Doc, Options};
    let dir = std::env::temp_dir().join(format!("quarb-session-absent-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("nosuch.json").display().to_string();
    let told = |spec: &MountSpec| {
        let e = Doc::open_spec(spec, &Options::default())
            .err()
            .expect("the file is not there");
        quarb::diagnostic::told(e.as_ref()).expect("the engine's error")
    };
    let said = format!(
        "reading {target}: No such file or directory (os error 2). Check the source: qua man \
         SOURCE_NOT_OPENED"
    );
    // under a name, and with none
    let named = MountSpec::parse(&format!("lib={target}"));
    assert_eq!(named.written(), format!("lib={target}"));
    assert_eq!(
        told(&named),
        format!("error SOURCE_NOT_OPENED (mount): mount 'lib={target}': {said}")
    );
    assert_eq!(
        told(&MountSpec::parse(&target)),
        format!("error SOURCE_NOT_OPENED (mount): mount '{target}': {said}")
    );
    // the door by a path alone tells the same
    let e = Doc::open(std::path::Path::new(&target), &Options::default())
        .err()
        .expect("the file is not there");
    assert_eq!(
        quarb::diagnostic::told(e.as_ref()).as_deref(),
        Some(format!("error SOURCE_NOT_OPENED (mount): mount '{target}': {said}").as_str())
    );
    // an option that a mount string does not have keeps its own code
    let e = Doc::open_spec(
        &MountSpec::parse(&format!("lib={target}?header=2")),
        &Options::default(),
    )
    .err()
    .expect("the option is refused");
    assert!(
        quarb::diagnostic::told(e.as_ref()).is_some_and(|line| line
            .starts_with("error SYNTAX (mount): parse error: unknown option 'header=' on ")),
        "{e:#}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
