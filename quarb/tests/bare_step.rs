//! `quarb::bare_step_spells`: whether `/NAME` reads as one child
//! step by that literal name. The lists are the names run against
//! the pinned build of 2026-12-01 over JSON keys (`/NAME/a::`
//! answered, or did not): the predicate is the parser's own answer,
//! and these hold it to what a query does.

use quarb::bare_step_spells;

#[test]
fn the_names_a_bare_step_spells() {
    for name in [
        "data",
        "a.b",
        "a.b.c",
        "x-",
        "-x",
        "a-b",
        ".git",
        "+x",
        "x+y",
        "a..b",
        "a.",
        "a_b",
        "_a",
        "a_",
        "9",
        "0",
        "00",
        "-0",
        "1.",
        ".5",
        "1.5",
        "1_000",
        "3U",
        "5km",
        "_km",
        "a_km",
        "1e5",
        "1e-5",
        "0x1f",
        "2026-12-01",
        "v1.2.3",
        "true",
        "null",
        "false",
        "div",
        "idiv",
        "mod",
        "and",
        "or",
        "not",
        "in",
        "T",
        "Z",
        "é",
        "é-ü",
        "日本",
        "a·b",
        "x·",
        "·a",
        "·",
        "._",
        "-.",
        "+_",
        "a.-",
        "1-2-3",
        "x.y_z",
    ] {
        assert!(bare_step_spells(name), "'{name}' is spelled bare");
    }
}

#[test]
fn the_names_a_bare_step_does_not_spell() {
    for name in [
        // characters no bare name holds
        "my data", "a/b", "/data", "x[1]", "k:v", "a*b", "$x", "a@b", "a#b", "a,b", "a=b", "a~b",
        "a!b", "a%b", "a&b", "a|b", "a?b", "a^b", "a<b", "(a)", "{a}", "a;b", "a\\b", "12:30",
        // what a step reads as something else
        "a--b", "a---b", "x--", "--x", "--", "a->b", "5_km", "10_W", "1.5_m", ".", "..", "...", "-",
        "_", "__", "+", "",
    ] {
        assert!(!bare_step_spells(name), "'{name}' is not spelled bare");
    }
}

/// The command line's `NAME=TARGET`: refused by name where NAME is
/// of a plain name's characters and no bare step spells it; any
/// other argument is not this function's to judge.
#[test]
fn a_named_target_under_a_name_no_step_spells_is_refused() {
    for arg in ["a--b=f.csv", "5_km=f.csv", "_=f.csv", "-=f.csv"] {
        let e = quarb::refused_mount_name(arg).expect(arg).to_string();
        let name = arg.split('=').next().unwrap();
        assert!(
            e.contains(&format!(
                "mount '{name}': no bare path step spells '{name}'"
            )),
            "{e}"
        );
        assert!(e.contains("('data=f.csv', read as '/data/…')"), "{e}");
    }
    for arg in [
        "grain=grain.csv",
        "ports-2026=p.json",
        "日本=f.csv",
        "plain.csv",
        "a.b=f.csv",
        "dir/x=y.csv",
        "=f.csv",
        "name=",
        "https://example.org/q?a=b",
    ] {
        assert!(quarb::refused_mount_name(arg).is_none(), "{arg}");
    }
}

/// Canonical text writes a step's name so that it reads back as that
/// name: in quotes wherever a bare step would read the text as
/// something else. `/"a--b"/x` was written back as `/a--b/x`, an
/// edge; `/"5_km"/x` as `/5_km/x`, one step named "5_km/x"; `/"_"/x`
/// as `/_/x`, which does not parse.
#[test]
fn canonical_text_quotes_a_name_no_bare_step_spells() {
    let canon = |q: &str| quarb::expand(q, &quarb::Defs::default()).unwrap();
    for name in [
        "a--b", "a---b", "x--", "--x", "--", "a->b", "5_km", "10_W", "1.5_m", "-", "_", "__", "+",
        "my data", "a/b", "x[1]", "k:v", "a*b",
    ] {
        let written = format!("/\"{name}\"/x::");
        let text = canon(&written);
        assert_eq!(text, written, "'{name}' stays quoted");
        assert_eq!(canon(&text), text, "'{name}' reads back as itself");
    }
    // what a bare step spells is written bare, and reads back
    for name in [
        "data",
        "a.b",
        "x-",
        "a-b",
        "x+y",
        "a_b",
        "1_000",
        "2026-12-01",
        "true",
        "div",
    ] {
        let text = canon(&format!("/\"{name}\"/x::"));
        assert_eq!(text, format!("/{name}/x::"), "'{name}' is written bare");
        assert_eq!(canon(&text), text);
    }
}
