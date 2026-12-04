//! A fragment where an operand stands. One that is a bare path goes
//! on as a path does: `&inf::price` is `/info::price`, as `--expand`
//! prints it. The fragment was the whole operand, and a projection
//! written after it was read as a projection of the operand's value,
//! a path's existence: `%(p = &inf::price)` answered null and
//! `[&inf::price > 10]` nothing, in silence. An operand's path takes
//! a fragment mid-walk as a branch's does: a predicate fragment
//! refines the step before it.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-fragop-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("books.json"),
        r#"{"books": [{"title": "The Iliad", "info": {"price": 12}},
                      {"title": "Anna Karenina", "info": {"price": 9}}]}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("cards.html"),
        "<html><body>\
         <div class=\"card\"><h3>Anna Karenina</h3><span class=\"price\">9</span>\
         <span class=\"old\">12</span></div>\
         <div class=\"card\"><h3>Iliad</h3><span class=\"price\">12</span></div>\
         <div class=\"ad\"><span class=\"price\">1</span></div>\
         </body></html>",
    )
    .unwrap();
    dir
}

fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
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

fn ok(dir: &Path, query: &str, file: &str) -> String {
    let (out, err, ran) = qua(dir, &[query, file]);
    assert!(ran, "{query}: {err}");
    assert_eq!(err, "", "{query}");
    out
}

#[test]
fn a_path_fragment_goes_on_as_a_path() {
    let d = fixture("path");
    let books = |q: &str| ok(&d, q, "books.json");
    // a projection after it is the path's
    assert_eq!(
        books("def &inf: /info; /books/* | %(::title; p = &inf::price)"),
        "%(title = \"The Iliad\"; p = 12) %(title = \"Anna Karenina\"; p = 9)"
    );
    // what `--expand` prints answers the same
    let (expanded, _, _) = qua(
        &d,
        &[
            "--expand",
            "def &inf: /info; /books/* | %(::title; p = &inf::price)",
            "books.json",
        ],
    );
    assert_eq!(expanded, "/books/* | %(::title; p = /info::price)");
    assert_eq!(
        books(&expanded),
        "%(title = \"The Iliad\"; p = 12) %(title = \"Anna Karenina\"; p = 9)"
    );
    // in a step's predicate, where it answered nothing
    assert_eq!(
        books("def &inf: /info; /books/*[&inf::price > 10]::title"),
        "The Iliad"
    );
    // in an expression, with steps after it, with a core field, and
    // one fragment after another
    assert_eq!(
        books("def &inf: /info; /books/* | %(p = &inf::price + 1)"),
        "%(p = 13) %(p = 10)"
    );
    assert_eq!(
        books("def &inf: /info; /books/* | %(p = &inf/price::)"),
        "%(p = 12) %(p = 9)"
    );
    assert_eq!(
        books("def &inf: /info; /books/* | %(n = &inf:name)"),
        "%(n = \"info\") %(n = \"info\")"
    );
    assert_eq!(
        books("def &inf: /info; def &pr: /price; /books/* | %(p = &inf&pr::)"),
        "%(p = 12) %(p = 9)"
    );
    // a fragment's anchor is kept
    assert_eq!(
        books("def &first: ^/books/*[1]/info; /books/* | %(p = &first::price)"),
        "%(p = 12) %(p = 12)"
    );
    // what was right stays: the fragment alone is its existence, a
    // body that carries its projection its value, a push's body a
    // query
    assert_eq!(
        books("def &inf: /info; /books/*[&inf]::title"),
        "The Iliad Anna Karenina"
    );
    assert_eq!(
        books("def &inf: /info::price; /books/* | %(p = &inf)"),
        "%(p = 12) %(p = 9)"
    );
    assert_eq!(
        books("def &inf: /info; /books/* | .p(&inf::price) | $.p"),
        "12 9"
    );
}

#[test]
fn an_operands_path_takes_a_predicate_fragment() {
    let d = fixture("predicate");
    let cards = |q: &str| ok(&d, q, "cards.html");
    // it refines the step before it, as in a branch's walk (the
    // operand's path did not read it: "expected ')' to close the
    // record")
    assert_eq!(
        cards(
            "def &cls($c): [:::classes = $c]; \
             //div&cls(\"card\") | %(t = /h3::; price = /span&cls(\"price\")::)"
        ),
        "%(t = \"Anna Karenina\"; price = \"9\") %(t = \"Iliad\"; price = \"12\")"
    );
    assert_eq!(
        cards("def &cls($c): [:::classes = $c]; //div&cls(\"card\")[/span&cls(\"old\")] | /h3::"),
        "Anna Karenina"
    );
}

/// A definition's parameter glued to a step, outside a template, is
/// told where it stands. (It was told as the leaf anchor, "'/row$'
/// is retired", of an anchor nobody wrote.)
#[test]
fn a_parameter_glued_to_a_step_is_told_where_it_stands() {
    let d = fixture("glued");
    let (out, err, ran) = qua(
        &d,
        &[
            "macro &m($col): /books/*$col @| unique | q(| ${$_}); ^ | &m(::title)",
            "books.json",
        ],
    );
    assert!(!ran, "{out}");
    assert!(
        err.contains(
            "the parameter '$col' is glued to the step '/*': in a definition's body a parameter \
             stands after a pipe, '/* | $col'; a quarq's template takes it glued, 'q(/*$col)'"
        ),
        "{err}"
    );
    // the template's glue, as it was
    assert_eq!(
        ok(
            &d,
            "macro &m($col): q(^/books/*$col @| count); ^ | &m(::title)",
            "books.json"
        ),
        "2"
    );
    // and the leaf anchor's own refusal, where no parameter follows
    let (_, err, ran) = qua(&d, &["/books/*$", "books.json"]);
    assert!(!ran);
    assert!(err.contains("'/*$' is retired"), "{err}");
}
