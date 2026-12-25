//! End-to-end tests: XPath expressions translated by the importer
//! and executed through the engine against a parsed XML document.

use quarb_xml::XmlAdapter;

const DOC: &str = r#"<?xml version="1.0"?>
<EXAMPLE prop1="gnome is great">
  <head>
   <title>Welcome to Gnome</title>
  </head>
  <chapter id="chapter1">
   <title>The Linux adventure</title>
   <p>bla bla bla ...</p>
   <image href="linus.gif"/>
   <p>...</p>
  </chapter>
  <chapter id="chapter2">
   <title>Chapter 2</title>
   <p>this is chapter 2 ...</p>
  </chapter>
  <chapter id="chapter3">
   <title>Chapter 3</title>
   <p>this is chapter 3 ...</p>
  </chapter>
</EXAMPLE>"#;

/// An XPath answers a node set; a Quarb navigation one thread per
/// arrival (spec: Expansion paths), so the round trip collapses
/// them where the query ends on nodes.
fn via_xpath(xpath: &str) -> Vec<String> {
    let mut query = quarb_xpath::translate(xpath).unwrap().query;
    let value_form = query.contains('|') || query.contains("::") || query.ends_with(')');
    if !value_form {
        query.push_str(" @| collapse");
    }
    let adapter = XmlAdapter::parse(DOC).unwrap();
    match quarb::run(&query, &adapter).unwrap() {
        quarb::QueryResult::Nodes(ns) => ns.into_iter().map(|n| adapter.locator(n)).collect(),
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
    }
}

#[test]
fn navigation() {
    assert_eq!(
        via_xpath("/child::EXAMPLE/child::head"),
        vec!["/EXAMPLE/head"]
    );
    assert_eq!(
        via_xpath("/descendant::title")[..2],
        ["/EXAMPLE/head/title", "/EXAMPLE/chapter[1]/title"]
    );
    assert_eq!(
        via_xpath("/descendant::p/ancestor::chapter"),
        vec![
            "/EXAMPLE/chapter[1]",
            "/EXAMPLE/chapter[2]",
            "/EXAMPLE/chapter[3]"
        ]
    );
    assert_eq!(
        via_xpath("//image/parent::chapter"),
        vec!["/EXAMPLE/chapter[1]"]
    );
    assert_eq!(via_xpath("//image/.."), vec!["/EXAMPLE/chapter[1]"]);
}

#[test]
fn predicates() {
    assert_eq!(
        via_xpath("//chapter[@id='chapter2']"),
        vec!["/EXAMPLE/chapter[2]"]
    );
    assert_eq!(
        via_xpath("//chapter[title='Chapter 3']"),
        vec!["/EXAMPLE/chapter[3]"]
    );
    assert_eq!(via_xpath("//chapter[image]"), vec!["/EXAMPLE/chapter[1]"]);
    assert_eq!(
        via_xpath("//chapter[not(image)]"),
        vec!["/EXAMPLE/chapter[2]", "/EXAMPLE/chapter[3]"]
    );
    assert_eq!(
        via_xpath("//chapter[image/@href='linus.gif']"),
        vec!["/EXAMPLE/chapter[1]"]
    );
    assert_eq!(
        via_xpath("//chapter[contains(@id, '3')]"),
        vec!["/EXAMPLE/chapter[3]"]
    );
    assert_eq!(via_xpath("//chapter[starts-with(@id, 'chap')]").len(), 3);
}

#[test]
fn projections_and_aggregates() {
    assert_eq!(
        via_xpath("//chapter/@id"),
        vec!["chapter1", "chapter2", "chapter3"]
    );
    assert_eq!(via_xpath("//head/title/text()"), vec!["Welcome to Gnome"]);
    assert_eq!(via_xpath("count(//p)"), vec!["4"]);
    assert_eq!(via_xpath("//head | //image").len(), 2);
}

#[test]
fn positional_predicates() {
    assert_eq!(via_xpath("//chapter[last()]"), vec!["/EXAMPLE/chapter[3]"]);
    assert_eq!(via_xpath("//chapter[last()]/@id"), vec!["chapter3"]);
    assert_eq!(
        via_xpath("//chapter[last()-1]"),
        vec!["/EXAMPLE/chapter[2]"]
    );
    // the last p of each parent, as XPath counts a position on
    // `//` (it was the last p of the whole document, with a note)
    assert_eq!(
        via_xpath("//p[last()]"),
        vec![
            "/EXAMPLE/chapter[1]/p[2]",
            "/EXAMPLE/chapter[2]/p",
            "/EXAMPLE/chapter[3]/p"
        ]
    );
    assert_eq!(
        via_xpath("//chapter[position() > 1]"),
        vec!["/EXAMPLE/chapter[2]", "/EXAMPLE/chapter[3]"]
    );
    assert_eq!(
        via_xpath("//chapter[position() <= 2]"),
        vec!["/EXAMPLE/chapter[1]", "/EXAMPLE/chapter[2]"]
    );
}

/// `[n]` positions among the step's per-source results. On a child
/// step this matches XPath exactly; on an abbreviated `//` step it
/// indexes the whole per-source descendant list (XPath positions
/// within each parent), which the importer flags in its notes.
#[test]
fn index_predicates() {
    // child axis: exact, no note
    let tr = quarb_xpath::translate("/EXAMPLE/chapter[2]").unwrap();
    assert!(tr.notes.is_empty());
    assert_eq!(
        via_xpath("/EXAMPLE/chapter[2]"),
        vec!["/EXAMPLE/chapter[2]"]
    );
    assert_eq!(
        via_xpath("/EXAMPLE/chapter[1]/p[2]"),
        vec!["/EXAMPLE/chapter[1]/p[2]"]
    );
    // abbreviated //: XPath positions within each parent, and the
    // translation is written so, with no note
    let tr = quarb_xpath::translate("//chapter[2]").unwrap();
    assert_eq!(tr.query, "(/*)*/chapter[2]");
    assert!(tr.notes.is_empty(), "{:?}", tr.notes);
    assert_eq!(via_xpath("//chapter[2]"), vec!["/EXAMPLE/chapter[2]"]);
    // ... and //p[1] is one p per chapter, as XPath answers (it was
    // the first p of the whole document)
    assert_eq!(
        via_xpath("//p[1]"),
        vec![
            "/EXAMPLE/chapter[1]/p[1]",
            "/EXAMPLE/chapter[2]/p",
            "/EXAMPLE/chapter[3]/p"
        ]
    );
}

/// `text()` is the element's immediate text nodes: `:::texts`, the
/// list of its text runs (ruling 2026-11-11). A terminal `text()`
/// spreads the lists into one answer per run; a compared `text()`
/// holds when any run satisfies the comparison.
#[test]
fn text_is_the_immediate_text_runs() {
    let tr = |x: &str| quarb_xpath::translate(x).unwrap();
    assert_eq!(tr("//p/text()").query, "//p:::texts | ...");
    // (a union of such paths has no one walk: under `--lenient`)
    assert_eq!(
        quarb_xpath::translate_lenient("//title/text() | //chapter/@id")
            .unwrap()
            .query,
        "//title:::texts || //chapter::id | ..."
    );
    assert_eq!(tr("count(//p/text())").query, "//p:::texts | ... @| count");
    assert_eq!(
        tr("//chapter[title/text() = 'Chapter 2']/@id").query,
        "//chapter[/title:::texts = \"Chapter 2\"]::id"
    );
    assert!(
        tr("//p/text()")
            .notes
            .iter()
            .any(|n| n.contains("':::texts' lists the element's immediate text runs"))
    );
    // a function reads the first text node in XPath: the first run
    let t = tr("//p[contains(text(), 'chapter')]");
    assert_eq!(t.query, "//p[(:::texts | first) *= \"chapter\"]");
    assert!(
        !t.notes
            .iter()
            .any(|n| n.contains("XPath reads the first text node"))
    );

    assert_eq!(via_xpath("//head/title/text()"), ["Welcome to Gnome"]);
    assert_eq!(
        via_xpath("//chapter[title/text() = 'Chapter 2']/@id"),
        ["chapter2"]
    );
    assert_eq!(via_xpath("count(//title/text())"), ["4"]);

    // mixed content: the runs, not the descendant text
    let mixed = XmlAdapter::parse(
        r#"<doc><p id="a">Hello <b>world</b> again</p><p id="b"><b>only</b></p></doc>"#,
    )
    .unwrap();
    let run = |x: &str| match quarb::run(&tr(x).query, &mixed).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    };
    assert_eq!(run("//p/text()"), ["Hello", "again"]);
    assert_eq!(run("//p[text() = 'again']/@id"), ["a"]);
    assert_eq!(
        run("//p[contains(text(), 'world')]/@id"),
        Vec::<String>::new()
    );
    assert_eq!(run("count(//p/text())"), ["2"]);
}

/// `--lenient` (the rulings of 2026-11-17): the two constructs the
/// strict translator refuses for want of an exact counterpart are
/// translated to the nearest one, each with its warning; strictly
/// they are refused, the refusal naming the flag; an expression
/// that needs no leniency translates as before.
#[test]
fn lenient_reads_a_relative_path_and_node() {
    let lenient = |x: &str| quarb_xpath::translate_lenient(x).unwrap();
    let run = |query: &str| -> Vec<String> {
        let adapter = XmlAdapter::parse(DOC).unwrap();
        match quarb::run(query, &adapter).unwrap() {
            quarb::QueryResult::Nodes(ns) => ns.into_iter().map(|n| adapter.locator(n)).collect(),
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        }
    };
    // a relative path: from the document root
    let tr = lenient("EXAMPLE/chapter/title");
    assert_eq!(tr.query, "/EXAMPLE/chapter/title");
    assert_eq!(
        tr.warnings,
        [
            "a relative path is read from the document root, where XPath reads it from the \
          caller's context node"
        ]
    );
    assert_eq!(run(&tr.query).len(), 3);
    assert_eq!(
        tr.query,
        quarb_xpath::translate("/EXAMPLE/chapter/title")
            .unwrap()
            .query
    );
    // node(): the elements of the step
    let tr = lenient("/EXAMPLE/chapter[1]/node()");
    assert_eq!(tr.query, "/EXAMPLE/chapter[1]/*");
    assert_eq!(
        tr.warnings,
        [
            "node(): the elements alone, where XPath selects text, comment and \
          processing-instruction nodes too"
        ]
    );
    assert_eq!(run(&tr.query).len(), 4);
    // both at once, each said once
    let tr = lenient("EXAMPLE/head/node()");
    assert_eq!(tr.query, "/EXAMPLE/head/*");
    assert_eq!(tr.warnings.len(), 2);

    // strictly: refused under the word of the reason, and marked as
    // a form the lenient translator takes (the line's tail names
    // the flag)
    let refused = |x: &str| {
        let e = quarb_xpath::translate(x).unwrap_err();
        let (code, reason, lenient) = e.not_translated().expect("a worded refusal");
        (code, reason.to_string(), lenient)
    };
    assert_eq!(
        refused("EXAMPLE/chapter"),
        (
            quarb::diagnostic::PATH_NOT_TRANSLATED,
            "relative paths (Quarb queries are root-anchored; start with / or //)".to_string(),
            true
        )
    );
    assert_eq!(
        refused("/EXAMPLE/node()"),
        (
            quarb::diagnostic::NODE_TEST_NOT_TRANSLATED,
            "node() (Quarb navigates elements only)".to_string(),
            true
        )
    );
    // a refusal the flag does not lift
    assert_eq!(
        refused("/EXAMPLE/following::p"),
        (
            quarb::diagnostic::AXIS_NOT_TRANSLATED,
            "the following:: axis (no Quarb equivalent)".to_string(),
            false
        )
    );
    // no leniency needed: the strict translation, no warning
    let tr = lenient("//chapter[@id = 'chapter2']/title");
    assert_eq!(
        tr.query,
        quarb_xpath::translate("//chapter[@id = 'chapter2']/title")
            .unwrap()
            .query
    );
    assert!(tr.warnings.is_empty());
    // what has no near construct stays refused under the flag
    assert!(quarb_xpath::translate_lenient("/EXAMPLE/following::p").is_err());
}

/// Valid XPath the translator has no form for is refused by the
/// code of the reason (the review of 2026-11-23): arithmetic in a
/// predicate was told as a predicate left open, "expected ']' to
/// close the predicate". A negative number has an exact translation
/// and is translated; it was "expected a predicate operand, found
/// -".
#[test]
fn xpath_with_no_translation_is_not_a_syntax_error() {
    for (xpath, op) in [
        ("//chapter[price div 2 > 5]", "div"),
        ("//chapter[position() mod 2 = 0]", "mod"),
        ("//chapter[price + 1 = 10]", "+"),
        ("//chapter[price * 2 > 5]", "*"),
        ("//chapter[@n - 1 = 5]", "-"),
    ] {
        let e = quarb_xpath::translate(xpath).unwrap_err();
        let reason = format!("arithmetic (the '{op}' operator)");
        assert_eq!(
            e.not_translated(),
            Some((
                quarb::diagnostic::CONSTRUCT_NOT_TRANSLATED,
                reason.as_str(),
                false
            )),
            "{xpath}: {e}"
        );
    }
    assert_eq!(
        quarb_xpath::translate("//chapter[@n=-750]").unwrap().query,
        "//chapter[::n = -750]"
    );
    assert!(via_xpath("//chapter[@n=-750]").is_empty());
}

/// More valid XPath with no translation, told by its name (the
/// review of 2026-12-17, bridges-sql B-M1). A position against
/// `last()` and two positions joined were syntax errors; a predicate
/// on a step of a sibling or ancestor axis was "unexpected trailing
/// '['"; a path in parentheses and a function at the top were
/// refused as relative paths, the refusal naming `--lenient`, under
/// which they were refused again; the self axis in a predicate was
/// "upward navigation".
#[test]
fn more_xpath_with_no_translation_is_told_by_its_name() {
    use quarb::diagnostic::{
        CONSTRUCT_NOT_TRANSLATED, FUNCTION_NOT_TRANSLATED, PATH_NOT_TRANSLATED,
        POSITION_NOT_TRANSLATED,
    };
    for (xpath, code, reason) in [
        (
            "//book[position() = last()]",
            POSITION_NOT_TRANSLATED,
            "position() = last() (the last node is written [last()], one before it [last() - 1])",
        ),
        (
            "//book[position() = 2 or position() = 3]",
            POSITION_NOT_TRANSLATED,
            "a position test joined to another condition with 'or'",
        ),
        (
            r#"//book[@id="b2"]/following-sibling::book[1]/@id"#,
            CONSTRUCT_NOT_TRANSLATED,
            "a predicate on a step of the following-sibling:: axis",
        ),
        (
            "//ref/ancestor::*[1]",
            CONSTRUCT_NOT_TRANSLATED,
            "a predicate on a step of the ancestor:: axis",
        ),
        (
            "(//book)[2]/@id",
            CONSTRUCT_NOT_TRANSLATED,
            "a path in parentheses",
        ),
        (
            "string(//book/title)",
            FUNCTION_NOT_TRANSLATED,
            "the string function",
        ),
        (
            "//*[self::title or self::author][1]",
            PATH_NOT_TRANSLATED,
            "the self:: axis inside a predicate (Quarb predicate paths descend from the \
             candidate node)",
        ),
    ] {
        // the same under `--lenient`, which lifts none of them
        for e in [
            quarb_xpath::translate(xpath).unwrap_err(),
            quarb_xpath::translate_lenient(xpath).unwrap_err(),
        ] {
            assert_eq!(
                e.not_translated(),
                Some((code, reason, false)),
                "{xpath}: {e}"
            );
        }
    }
    // what translated does: the steps of those axes with no
    // predicate, a position alone, the last
    for (xpath, query) in [
        ("//book/following-sibling::book", "//book>>book"),
        ("//book[position() = 2]", "(/*)*/book[2]"),
        ("//book[last()]", "(/*)*/book[-1]"),
        (
            r#"//book[@id = "b1" or @id = "b2"]"#,
            r#"//book[::id = "b1" || ::id = "b2"]"#,
        ),
    ] {
        assert_eq!(
            quarb_xpath::translate(xpath).unwrap().query,
            query,
            "{xpath}"
        );
    }
}
