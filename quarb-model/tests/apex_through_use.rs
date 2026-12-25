//! A second mount with no name is refused as an apex mount that is
//! not alone, whichever way it comes (spec: The Mount Statement, "A
//! second mount string beside it, in the same statement or in
//! another, a mount that `use` brings, ... two mount strings with no
//! name are refused the same way").
//!
//! Through `use` the two were compared as names, the empty one too,
//! so the model was refused as a name declared twice: "use
//! sub.model: mount '' is already declared" (the review of
//! 2026-12-17, bridges-sql B-MD2).

use quarb_model::parse_model_file;

fn dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-model-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn two_apex_mounts_through_use_are_an_apex_mount_not_alone() {
    let dir = dir("apex-use");
    std::fs::write(dir.join("sub.model"), "mount odyssey.json;\n").unwrap();
    std::fs::write(
        dir.join("main.model"),
        "mount iliad.json;\nuse sub.model;\n",
    )
    .unwrap();
    let e = parse_model_file(&dir.join("main.model")).unwrap_err();
    assert_eq!(e.code(), Some("APEX_NOT_ALONE"), "{e}");
    assert!(
        e.contains("'iliad.json' has 'odyssey.json' beside it"),
        "{e}"
    );
    assert!(!e.contains("already declared"), "{e}");
}

#[test]
fn two_used_models_with_an_apex_mount_each_are_refused_the_same_way() {
    let dir = dir("apex-two-used");
    std::fs::write(dir.join("a.model"), "mount iliad.json;\n").unwrap();
    std::fs::write(dir.join("b.model"), "mount odyssey.json;\n").unwrap();
    std::fs::write(dir.join("main.model"), "use a.model;\nuse b.model;\n").unwrap();
    let e = parse_model_file(&dir.join("main.model")).unwrap_err();
    assert_eq!(e.code(), Some("APEX_NOT_ALONE"), "{e}");
    assert!(!e.contains("already declared"), "{e}");
}

#[test]
fn a_name_declared_twice_through_use_keeps_its_refusal() {
    let dir = dir("name-twice-use");
    std::fs::write(dir.join("sub.model"), "mount lib=odyssey.json;\n").unwrap();
    std::fs::write(
        dir.join("main.model"),
        "mount lib=iliad.json;\nuse sub.model;\n",
    )
    .unwrap();
    let e = parse_model_file(&dir.join("main.model")).unwrap_err();
    assert_eq!(e.code(), Some("DECLARED_TWICE"), "{e}");
    assert!(e.contains("mount 'lib' is already declared"), "{e}");
}

/// A declaration made twice is refused at load whichever of the two
/// comes through `use` and wherever the `use` line stands (spec:
/// Model Files, "a name declared twice in one scope" is "refused at
/// load"; "Declaring the same index twice is refused"; the
/// statements of a used file "join the user's ahead of its own").
///
/// The used file's properties, indexes and weight potentials were
/// joined unasked: with the `use` line first the statement's own
/// check refused the second declaration, and with it last the model
/// loaded with no word, as two used models that declare one property
/// did (the review of 2026-12-17, bridges-sql B-MD1).
#[test]
fn a_declaration_made_twice_through_use_is_refused_in_either_order() {
    for (word, statement, told) in [
        (
            "property",
            "property /books/*::x = ::id + 100;",
            "property ::x is already declared on /books/*",
        ),
        (
            "index",
            "index /books/*::author;",
            "index /books/*::author is already declared",
        ),
        (
            "weight-potential",
            "weight-potential /books/*::id<_m>;",
            "weight-potential /books/*::id is already declared",
        ),
    ] {
        let dir = dir(&format!("twice-{word}"));
        std::fs::write(dir.join("sub.model"), format!("{statement}\n")).unwrap();
        // the `use` line last: it loaded
        std::fs::write(
            dir.join("last.model"),
            format!("{statement}\nuse sub.model;\n"),
        )
        .unwrap();
        let e = parse_model_file(&dir.join("last.model")).unwrap_err();
        assert_eq!(e.code(), Some("DECLARED_TWICE"), "{word}: {e}");
        assert!(e.contains(told), "{word}: {e}");
        // the `use` line first: refused before and now
        std::fs::write(
            dir.join("first.model"),
            format!("use sub.model;\n{statement}\n"),
        )
        .unwrap();
        let e = parse_model_file(&dir.join("first.model")).unwrap_err();
        assert_eq!(e.code(), Some("DECLARED_TWICE"), "{word}: {e}");
        // two used models, the user declaring none
        std::fs::write(dir.join("sub2.model"), format!("{statement}\n")).unwrap();
        std::fs::write(dir.join("two.model"), "use sub.model;\nuse sub2.model;\n").unwrap();
        let e = parse_model_file(&dir.join("two.model")).unwrap_err();
        assert_eq!(e.code(), Some("DECLARED_TWICE"), "{word}: {e}");
        assert!(e.contains(told), "{word}: {e}");
    }
}

/// One used model reached twice is read once, and declares nothing
/// twice.
#[test]
fn a_model_used_by_two_models_declares_nothing_twice() {
    let dir = dir("used-by-two");
    std::fs::write(
        dir.join("base.model"),
        "property /books/*::x = ::id + 100;\n",
    )
    .unwrap();
    std::fs::write(dir.join("a.model"), "use base.model;\n").unwrap();
    std::fs::write(dir.join("b.model"), "use base.model;\n").unwrap();
    std::fs::write(dir.join("main.model"), "use a.model;\nuse b.model;\n").unwrap();
    let model = parse_model_file(&dir.join("main.model")).unwrap();
    assert_eq!(model.properties.len(), 1);
}
