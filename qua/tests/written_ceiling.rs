//! A written ceiling stands (spec: Quantifier bound; the user's
//! ruling of 2026-11-28): `{m;n}` and `{n}`, on a walk and on a
//! quantified push, run to what the query writes, above the
//! quantifier bound (32 by default) as below it, up to 100,000
//! rounds. The bound guards the open forms alone, `+`, `*` and
//! `{m;}`, and their refusals name the ceiling before the switch.
//! Held on the `qua` program over a book nested 45 parts deep, the
//! case of the ruling. (Through 0.75 a ceiling above the bound was
//! refused up front: "the pattern's explicit ceiling (40) exceeds
//! the quantifier bound (32)".)

use std::path::{Path, PathBuf};

fn dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-ceiling-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The book: `depth` parts, each inside the one before.
fn book(tag: &str, depth: usize) -> PathBuf {
    let d = dir(tag);
    let mut text = String::from(r#"{"book": "#);
    for _ in 0..depth {
        text.push_str(r#"{"part": "#);
    }
    text.push_str("{}");
    for _ in 0..depth {
        text.push('}');
    }
    text.push('}');
    std::fs::write(d.join("book.json"), text).unwrap();
    d
}

/// One run of `qua` in `dir`: its output on one line, what it said
/// beside it, whether it answered.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("QUARB_OFFLINE", "localhost")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .replace('\n', " "),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

/// The answer of a run that answers and says nothing beside it.
fn quiet(dir: &Path, args: &[&str]) -> String {
    let (out, err, ran) = qua(dir, args);
    assert!(ran, "{args:?}: {err}");
    assert_eq!(err, "", "{args:?}");
    out
}

/// What a refused run says.
fn refused(dir: &Path, args: &[&str]) -> String {
    let (out, err, ran) = qua(dir, args);
    assert!(!ran, "{args:?} ran: {out}");
    err
}

#[test]
fn a_walk_runs_to_its_written_ceiling() {
    let d = book("walk", 45);
    // above the bound, within the book: 40 parts, and in silence,
    // five parts still below (reaching a written ceiling with edges
    // left is the depth the author asked for)
    assert_eq!(
        quiet(&d, &["/book(/part){1;40} @| count", "book.json"]),
        "40"
    );
    // the exact count: the one part at that depth
    assert_eq!(quiet(&d, &["/book(/part){40} @| count", "book.json"]), "1");
    // a ceiling past the book's depth: every part, the walk ended
    // by the data
    assert_eq!(
        quiet(&d, &["/book(/part){1;700} @| count", "book.json"]),
        "45"
    );
    // a floor above the bound under a written ceiling stands too
    assert_eq!(
        quiet(&d, &["/book(/part){40;44} @| count", "book.json"]),
        "5"
    );
    // with a reach: the deepest part within the ceiling
    assert_eq!(
        quiet(&d, &["/book(/part){1;40}! | $steps", "book.json"]),
        "40"
    );
    // inside the bound, as before
    assert_eq!(
        quiet(&d, &["/book(/part){1;20} @| count", "book.json"]),
        "20"
    );
}

#[test]
fn the_bound_guards_the_open_forms() {
    let d = book("open", 45);
    // the open closure is told the bound was reached, the ceiling
    // named before the switch
    for (q, form) in [
        ("/book(/part)+ @| count", "'{1;n}'"),
        ("/book(/part)* @| count", "'{;n}'"),
        ("/book(/part){2;} @| count", "'{2;n}'"),
    ] {
        let e = refused(&d, &[q, "book.json"]);
        assert!(
            e.starts_with(
                "error QUANTIFIER_BOUND (round 32): refused: quantifier bound reached at round 32"
            ),
            "{q}: {e}"
        );
        let (ceiling, switch) = (e.find(form), e.find("raise --quantifier-bound"));
        assert!(ceiling.is_some() && ceiling < switch, "{q}: {e}");
    }
    // an open form whose minimum is above the bound: refused up
    // front, the ceiling first
    let e = refused(&d, &["/book(/part){40;} @| count", "book.json"]);
    assert_eq!(
        e,
        "error QUANTIFIER_BOUND (the quantifier): refused: the pattern's minimum (40) exceeds \
         the quantifier bound (32), which guards an open quantifier: write a ceiling, '{40;n}' \
         (a written ceiling stands above the bound), or raise --quantifier-bound. Give a bound: \
         qua man QUANTIFIER_BOUND"
    );
    // the switch is still the other way, and the walk a shallower
    // book ends on its own needs neither
    assert_eq!(
        quiet(
            &d,
            &[
                "--quantifier-bound=64",
                "/book(/part)+ @| count",
                "book.json"
            ]
        ),
        "45"
    );
    let shallow = book("shallow", 20);
    assert_eq!(
        quiet(&shallow, &["/book(/part)+ @| count", "book.json"]),
        "20"
    );
}

#[test]
fn a_written_ceiling_has_a_most() {
    let d = book("most", 45);
    // 100,000 rounds is the most a written ceiling may ask: the
    // walk ends at the book's depth long before
    assert_eq!(
        quiet(&d, &["/book(/part){1;100000} @| count", "book.json"]),
        "45"
    );
    // one past it is refused up front and names the switch
    let e = refused(&d, &["/book(/part){1;100001} @| count", "book.json"]);
    assert_eq!(
        e,
        "error QUANTIFIER_BOUND (the quantifier): refused: the pattern's explicit ceiling \
         (100001) exceeds the most a written ceiling may ask (100000) and the quantifier bound \
         (32); raise --quantifier-bound. Give a bound: qua man QUANTIFIER_BOUND"
    );
    // which is then the one way past
    assert_eq!(
        quiet(
            &d,
            &[
                "--quantifier-bound=100001",
                "/book(/part){1;100001} @| count",
                "book.json"
            ]
        ),
        "45"
    );
}

#[test]
fn a_quantified_push_runs_to_its_written_ceiling() {
    let d = dir("push");
    // the ruling's own case
    assert_eq!(quiet(&d, &["= .(1) | .($. + 1){40} | $."]), "41");
    assert_eq!(quiet(&d, &["= .(1) | .($. + 1){1;40} | $."]), "41");
    assert_eq!(quiet(&d, &["= .(1) | .($. + 1){35;40} | $."]), "41");
    // a ceiling the push never reaches: it stops where a round
    // changes nothing
    assert_eq!(
        quiet(
            &d,
            &["= .v(5) | .v(($.v > 8 ? $.v : $.v + 1)){1;5000} | $.v"]
        ),
        "9"
    );
    // the open loop is told the bound, the ceiling first
    let e = refused(&d, &["= .(1) | .($. + 1){1;} | $."]);
    let (ceiling, switch) = (e.find("'{1;n}'"), e.find("raise --quantifier-bound"));
    assert!(
        e.contains("still moving at the quantifier bound (32)")
            && ceiling.is_some()
            && ceiling < switch,
        "{e}"
    );
    // an open loop's minimum above the bound, and a ceiling past
    // the most one may ask: refused up front
    let e = refused(&d, &["= .(1) | .($. + 1){40;} | $."]);
    assert!(
        e.contains("the loop's minimum (40) exceeds the quantifier bound (32)")
            && e.contains("'{40;n}'"),
        "{e}"
    );
    let e = refused(&d, &["= .(1) | .($. + 1){100001} | $."]);
    assert!(
        e.contains(
            "the loop's explicit ceiling (100001) exceeds the most a written ceiling may ask \
             (100000) and the quantifier bound (32); raise --quantifier-bound"
        ),
        "{e}"
    );
}
