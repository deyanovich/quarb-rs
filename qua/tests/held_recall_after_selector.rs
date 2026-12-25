//! A held quarq recalled after a fold's selector is the command (the
//! user's ruling of 2026-12-18, AS162: "agreed, let it through as the
//! parenthesized form"). The specification, the fold over the rows:
//! "A held quarq recalled there with the fragment sigil is that
//! command, read as the recall in parentheses: `|{:Pclass} &$,q` is
//! `|{:Pclass} (&$,q)` and `@|{.g} &$.q` is `@|{.g} (&$.q)`." Until
//! 0.80 the bare recall was refused with a fragment, an expansion
//! and a parameter, which stay refused.
//!
//! Every value held here is what the tool printed when the work was
//! built, each bare spelling beside its parenthesised one.

use std::path::{Path, PathBuf};

const HOST: &str = "name,side,ships\n\
Achilles,Achaean,50\n\
Ajax,Achaean,12\n\
Odysseus,Achaean,12\n\
Hector,Trojan,0\n\
Sarpedon,Trojan,0\n";

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-held-recall-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("host.csv"), HOST).unwrap();
    dir
}

/// Standard output folded to one line, standard error trimmed, and
/// whether the run succeeded.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

const ROWS: &str = "/row @| # | .s(q(%(ships = (:ships | sum); n = count)))";
const THREADS: &str = "/row | .c(::side) | .f(q(count))";

#[test]
fn over_the_rows_the_bare_recall_is_the_parenthesised_one() {
    let d = fixture("rows");
    let table = r#"#(@(side; ships; n); %("Achaean"; 74; 3); %("Trojan"; 0; 2))"#;
    for recall in ["&$.s", "(&$.s)"] {
        let (out, err, good) = qua(&d, &[&format!("{ROWS} |{{:side}} {recall}"), "host.csv"]);
        assert_eq!(
            (out.as_str(), err.as_str(), good),
            (table, "", true),
            "{recall}"
        );
        // one canonical text for both
        let (out, _, _) = qua(
            &d,
            &[
                "--expand",
                &format!("{ROWS} |{{:side}} {recall}"),
                "host.csv",
            ],
        );
        assert_eq!(out, format!("{ROWS} |{{:side}} (&$.s)"), "{recall}");
    }
    // a quarq that answers one value brings no name for its column,
    // and the refusal names the record with the bare recall in it
    for recall in ["&$.n", "(&$.n)"] {
        let (out, err, good) = qua(
            &d,
            &[
                &format!("/row @| # | .n(q(count)) |{{:side}} {recall}"),
                "host.csv",
            ],
        );
        assert_eq!(
            (out.as_str(), err.as_str(), good),
            (
                "",
                "error REFUSED (query): refused: the fold over the rows lays its results under \
                 named columns, and the result of '(&$.n)' is one value with no name: a record \
                 names them, '|{:side} %(name = &$.n)'",
                false
            ),
            "{recall}"
        );
    }
    let (out, err, good) = qua(
        &d,
        &["/row @| # | .n(q(count)) |{:side} %(n = &$.n)", "host.csv"],
    );
    assert_eq!(
        (out.as_str(), err.as_str(), good),
        (
            r#"#(@(side; n); %("Achaean"; 3); %("Trojan"; 2))"#,
            "",
            true
        )
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn by_a_regula_the_bare_recall_is_the_parenthesised_one() {
    let d = fixture("threads");
    // the late-bound application and the windowed one
    for (recall, answer) in [("&$.f", "3 2"), ("&$.f!", "3 2")] {
        let bare = qua(&d, &[&format!("{THREADS} @|{{.c}} {recall}"), "host.csv"]);
        assert_eq!(
            (bare.0.as_str(), bare.1.as_str(), bare.2),
            (answer, "", true),
            "{recall}"
        );
        assert_eq!(
            qua(&d, &[&format!("{THREADS} @|{{.c}} ({recall})"), "host.csv"]),
            bare,
            "{recall}"
        );
    }
    // the frozen closure goes the same way, whatever it answers
    let bare = qua(&d, &[&format!("{THREADS} @|{{.c}} &$.f!!"), "host.csv"]);
    assert_eq!(
        qua(&d, &[&format!("{THREADS} @|{{.c}} (&$.f!!)"), "host.csv"]),
        bare
    );
    assert!(bare.2, "{}", bare.1);
    let (out, _, _) = qua(
        &d,
        &["--expand", &format!("{THREADS} @|{{.c}} &$.f"), "host.csv"],
    );
    assert_eq!(out, format!("{THREADS} @|{{.c}} (&$.f)"));
    let _ = std::fs::remove_dir_all(&d);
}

/// The recall stands alone after a selector, as after the plain
/// pipe: an operator after it takes the parentheses written.
#[test]
fn an_operator_after_the_bare_recall_takes_the_parentheses() {
    let d = fixture("operator");
    let (out, err, good) = qua(&d, &[&format!("{THREADS} @|{{.c}} (&$.f) + 1"), "host.csv"]);
    assert_eq!((out.as_str(), err.as_str(), good), ("4 3", "", true));
    for query in [
        format!("{THREADS} @|{{.c}} &$.f + 1"),
        format!("{THREADS} | &$.f + 1"),
        format!("{ROWS} |{{:side}} &$.s + 1"),
    ] {
        let (out, err, good) = qua(&d, &[&query, "host.csv"]);
        assert!(!good && out.is_empty(), "{query}: {out}");
        assert!(
            err.starts_with(
                "error SYNTAX (query): parse error: unexpected trailing input at '+' (at character "
            ),
            "{query}: {err}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// A fragment, an expansion and a parameter stay refused after a
/// selector, in the words they had.
#[test]
fn a_fragment_after_a_selector_stays_refused() {
    let d = fixture("refused");
    let (_, err, good) = qua(&d, &["def &n: | count; /row @| # |{:side} &n", "host.csv"]);
    assert!(!good, "{err}");
    assert!(
        err.contains(
            "the fold's selector takes a command written out (|{:k} count); a fragment, an \
             expansion or a parameter stands after a bare '|'"
        ),
        "{err}"
    );
    let (_, err, good) = qua(
        &d,
        &["def &n: @| count; /row | .c(::side) @|{.c} &n", "host.csv"],
    );
    assert!(!good, "{err}");
    assert!(
        err.contains(
            "the fold's selector takes a command written out (@|{.g} count); a fragment, an \
             expansion or a parameter stands after a bare '@|'"
        ),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&d);
}
