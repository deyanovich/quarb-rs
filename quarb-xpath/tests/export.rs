//! Exporter assertions, plus the differential rig: the emitted
//! XPath runs through `xmllint --xpath` and the original Quarb
//! through the engine, over the same document. Skips gracefully
//! when `xmllint` is not installed.

use quarb_xpath::export;
use std::process::Command;

const DOC: &str = r#"<?xml version="1.0"?>
<library>
  <shelf label="history">
    <book id="b1" pages="512"><title>The Histories</title></book>
    <book id="b2" pages="606"><title>The Peloponnesian War</title></book>
  </shelf>
  <shelf label="gothic">
    <book id="b3" pages="412"><title>Dracula</title></book>
  </shelf>
</library>"#;

/// The expression the exporter shows, the forms that answer
/// otherwise admitted (`--lenient`).
fn x(quarb: &str) -> String {
    quarb_xpath::export_lenient(quarb).unwrap().query
}

#[test]
fn translations() {
    assert_eq!(x("//book/title::"), "//book/title/text()");
    assert_eq!(x("//book[::pages > 500]::id"), "//book[@pages > 500]/@id");
    assert_eq!(x("//book @| count"), "count(//book)");
    assert_eq!(x("//book::pages @| sum"), "sum(//book/@pages)");
    // a position on `//` is counted among all the descendants: the
    // explicit axis (XPath's own `//book[last()]` is the last of
    // each parent)
    assert_eq!(x("//book[-1]::id"), "/descendant::book[last()]/@id");
    assert_eq!(x("//shelf/book[-1]::id"), "//shelf/book[last()]/@id");
    assert_eq!(x("//h2>>p::"), "//h2/following-sibling::p/text()");
    assert_eq!(
        x("//book[!(::pages > 400)]::id"),
        "//book[not((@pages > 400))]/@id"
    );
    assert_eq!(
        x("//title:: || //author::"),
        "//title/text() | //author/text()"
    );
    assert_eq!(
        x("//shelf/book[1..2]::id"),
        "//shelf/book[position() >= 1 and position() <= 2]/@id"
    );
    // a negated ordering is its ordering negated whole
    assert_eq!(
        x("//book[::pages !> 500]::id"),
        "//book[not(@pages > 500)]/@id"
    );
    assert_eq!(
        x("//book[::pages !< 500 && ::pages !>= 600]::id"),
        "//book[(not(@pages < 500) and not(@pages >= 600))]/@id"
    );
    // a node with no children (the leaf anchor `//book$` until 0.74)
    assert_eq!(x("//book[:is-leaf] @| count"), "count(//book[not(*)])");
    assert_eq!(x("//book[!:is-leaf]"), "//book[not(not(*))]");
}

#[test]
fn refusals() {
    let err = |q: &str| export(q).unwrap_err().to_string();
    assert!(err("//book[::t == (/x/)]").contains("regex"));
    assert!(err("//*.rs").contains("glob"));
    assert!(err("//book<block>").contains("trait"));
    assert!(err("/a <=> /b[::x = $$0::x]").contains("correlation"));
    assert!(err("//book | upper").contains("pipeline"));
    assert!(err("//book @| mean").contains("count() and sum()"));
    // a branch's own chain of fields after its projection: the
    // attribute would be answered for the field
    assert!(err("/a::head:year || /b::title").contains("a field read after a projection"));
    // a negation takes what stands right after it: as a comparison's
    // side it is a truth value, and the refusal says how the
    // comparison is negated
    assert!(
        err("//book[!::pages > 500]::id")
            .contains("a negation as an operand: '!' takes what stands right after it")
    );
}

#[test]
fn differential_against_xmllint() {
    if Command::new("xmllint").arg("--version").output().is_err() {
        eprintln!("skipping: xmllint !installed");
        return;
    }
    let dir = std::env::temp_dir().join("quarb-xpath-export-test");
    std::fs::create_dir_all(&dir).unwrap();
    let doc = dir.join("library.xml");
    std::fs::write(&doc, DOC).unwrap();
    let adapter = quarb_xml::XmlAdapter::parse(DOC).unwrap();

    // Numeric results compare exactly.
    let cases = [
        "//book @| count",
        "//book::pages @| sum",
        "//book[::pages > 500] @| count",
        "//shelf[::label = \"gothic\"]/book @| count",
        "//book[!(::pages > 500)] @| count",
        // the negated orderings, an attribute no book has among them
        // (nothing is greater: every book), and a path that reaches
        // several nodes (the shelf where no book is over 600 pages)
        "//book[::pages !> 500] @| count",
        "//book[::pages !<= 512] @| count",
        "//book[::pages !< 512] @| count",
        "//book[::pages !>= 606] @| count",
        "//book[::year !> 1800] @| count",
        "//shelf[/book::pages !> 600] @| count",
        "//shelf[!(/book::pages > 600)] @| count",
    ];
    for quarb in cases {
        let xpath = export(quarb).unwrap().query;
        let out = Command::new("xmllint")
            .args(["--xpath", &xpath, doc.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(out.status.success(), "xmllint failed for {xpath}");
        let lint = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let got = match quarb::run(quarb, &adapter).unwrap() {
            quarb::QueryResult::Values(vs) => vs
                .iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join("\n"),
            quarb::QueryResult::Nodes(_) => panic!("expected values for {quarb}"),
        };
        // xmllint prints a whole XPath number bare; Quarb keeps the
        // float's point (ruling 2026-11-06): compare without it
        let got_bare = got
            .strip_suffix(".0")
            .map(str::to_string)
            .unwrap_or(got.clone());
        assert!(
            got == lint || got_bare == lint,
            "differential mismatch for: {quarb}: {got} vs {lint}"
        );
    }
}

/// `:::texts`, the element's immediate text runs, is `text()`
/// (ruling 2026-11-11); the spread after it is the shape `text()`
/// already has. The bare projection still exports to `text()` with
/// its note: it is all the descendant text.
#[test]
fn the_text_runs_export_as_text() {
    assert_eq!(x("//book/title:::texts | ..."), "//book/title/text()");
    assert_eq!(x("//book/title:::texts"), "//book/title/text()");
    assert_eq!(
        x("//book/title:::texts | ... @| count"),
        "count(//book/title/text())"
    );
    assert_eq!(
        x("//book[/title:::texts = \"Anna Karenina\"]::id"),
        "//book[title/text() = \"Anna Karenina\"]/@id"
    );
    // without `--lenient` the text runs are refused by their code:
    // `text()` keeps the white space `:::texts` leaves out
    assert!(matches!(
        export("//book/title:::texts | ..."),
        Err(quarb_xpath::XPathError::Lenient(code, _)) if code == "TEXTS_NOT_TRANSLATED"
    ));
    let t = quarb_xpath::export_lenient("//book/title:::texts | ...").unwrap();
    assert!(
        t.warnings
            .iter()
            .any(|n| n.contains("':::texts' lists the element's immediate text runs")),
        "{:?}",
        t.warnings
    );
    // the other facts have no XPath
    assert!(export("//book:::tag").is_err());
    // and a spread after anything else is still a pipeline
    assert!(export("//book::id | ...").is_err());
}

/// A text is written as XPath 1.0 reads it, which has no escape: in
/// the quote the text does not hold, and by `concat()` where it
/// holds both (the review of 2026-11-23). It stood between double
/// quotes as it was, and a double quote in it ended the literal.
#[test]
fn a_text_takes_the_quote_it_does_not_hold() {
    assert_eq!(x(r#"//book[::id = "plain"]"#), r#"//book[@id = "plain"]"#);
    assert_eq!(
        x(r#"//book[::id = "say \"hi\""]"#),
        r#"//book[@id = 'say "hi"']"#
    );
    assert_eq!(
        x(r#"//book[::id = "it's \"x\""]"#),
        r#"//book[@id = concat("it's ", '"', "x", '"', "")]"#
    );
}

/// A predicate path that opens with `//` searches below the
/// candidate, `.//name`: both slashes were taken, and the search
/// became a test of the children.
#[test]
fn a_predicate_path_keeps_its_descent() {
    assert_eq!(x("//book[//tag]::id"), "//book[.//tag]/@id");
    assert_eq!(x("//book[/tag]::id"), "//book[tag]/@id");
}

/// A Quarb query that does not parse is told as that, not as a
/// syntax error of XPath.
#[test]
fn a_query_that_does_not_parse_is_the_parsers_error() {
    let e = export("//book[").unwrap_err().to_string();
    assert!(e.starts_with("parse error: "), "{e}");
    assert!(!e.contains("XPath syntax error"), "{e}");
}

/// One of the bridge's programs run on a query: whether it answered,
/// what it wrote, what it told.
fn program(exe: &str, args: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(exe)
        .env("QUARB_LOCALE", "C")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

/// The programs tell a refusal and a lenient translation's warning by
/// the lines `qua` prints for them.
#[test]
fn the_programs_tell_by_the_coded_lines() {
    let q = "//book/title:::texts";
    let (ok, out, err) = program(env!("CARGO_BIN_EXE_quarb2xpath"), &[q]);
    assert!(!ok, "{out}");
    assert!(
        err.starts_with("error TEXTS_NOT_TRANSLATED (xpath): text(): ':::texts' lists")
            && err
                .trim_end()
                .ends_with("Or pass --lenient: qua man TEXTS_NOT_TRANSLATED"),
        "{err}"
    );
    let (ok, out, err) = program(env!("CARGO_BIN_EXE_quarb2xpath"), &["--lenient", q]);
    assert!(ok, "{err}");
    assert_eq!(out, "//book/title/text()\n");
    assert!(
        err.starts_with("warning LENIENT_TRANSLATION (xpath): text(): ':::texts' lists")
            && err
                .trim_end()
                .ends_with("The strict form: qua man LENIENT_TRANSLATION"),
        "{err}"
    );
    // the program that reads XPath: a union with no one walk
    let (ok, out, err) = program(env!("CARGO_BIN_EXE_xpath2quarb"), &["//a | //b | //x/c"]);
    assert!(!ok, "{out}");
    assert!(
        err.starts_with("error PATH_UNION_NOT_TRANSLATED (xpath): a union of paths")
            && err
                .trim_end()
                .ends_with("Or pass --lenient: qua man PATH_UNION_NOT_TRANSLATED"),
        "{err}"
    );
    let (ok, out, err) = program(
        env!("CARGO_BIN_EXE_xpath2quarb"),
        &["--lenient", "//a | //b | //x/c"],
    );
    assert!(ok, "{err}");
    assert_eq!(out, "//a || //b || //x/c\n");
    assert!(
        err.starts_with("warning LENIENT_TRANSLATION (xpath): a union of paths")
            && err
                .trim_end()
                .ends_with("The strict form: qua man LENIENT_TRANSLATION"),
        "{err}"
    );
    // and the exact form says nothing
    let (ok, out, err) = program(env!("CARGO_BIN_EXE_xpath2quarb"), &["//title | //author"]);
    assert!(ok, "{err}");
    assert_eq!((out.as_str(), err.as_str()), ("//(title || author)\n", ""));
}

/// The translators take their text alike (the review of 2026-12-17,
/// bridges-sql W-6): the operand, or standard input where none is
/// given, and a second operand is refused with the usage line.
/// `jq2quarb` and `xpath2quarb` read no standard input and answered
/// the usage line for it; `sql2quarb` passed over a second operand
/// in silence.
#[test]
fn the_programs_take_an_operand_or_standard_input() {
    use std::io::Write;
    let piped = |exe: &str, text: &str| -> (Option<i32>, String) {
        let mut child = std::process::Command::new(exe)
            .env("QUARB_LOCALE", "C")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        (out.status.code(), String::from_utf8(out.stdout).unwrap())
    };
    let two = |exe: &str, a: &str, b: &str| -> (Option<i32>, String, String) {
        let out = std::process::Command::new(exe)
            .args([a, b])
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8_lossy(&out.stderr).to_string(),
        )
    };
    for (exe, text, written, usage, second) in [
        (
            env!("CARGO_BIN_EXE_xpath2quarb"),
            "//a",
            "//a\n",
            "usage: xpath2quarb [--lenient] [XPATH]",
            "//b",
        ),
        (
            env!("CARGO_BIN_EXE_quarb2xpath"),
            "//a",
            "//a\n",
            "usage: quarb2xpath [--lenient] [QUERY]",
            "//b",
        ),
    ] {
        // the operand, and the same text on standard input with the
        // line break a shell closes it with
        let (ok, out, _) = program(exe, &[text]);
        assert!(ok, "{exe}");
        assert_eq!(out, written, "{exe}");
        assert_eq!(
            piped(exe, &format!("{text}\n")),
            (Some(0), written.to_string()),
            "{exe}"
        );
        // a second operand
        let (code, out, err) = two(exe, text, second);
        assert_eq!(code, Some(2), "{exe}");
        assert_eq!(out, "", "{exe}");
        assert_eq!(err, format!("{usage}\n"), "{exe}");
    }
}
