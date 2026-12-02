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
