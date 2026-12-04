//! The translators answer as the other tool does, or say that they
//! do not (ruling 2026-11-24: "a differing answer is a refusal unless
//! `--lenient`", and "the translators refusal in those situations
//! should always point to --lenient in the error diagnostic"; where
//! an exact Quarb form exists, that form is the translation and
//! nothing is said).
//!
//! The answers here were taken from jq and xmllint over the same
//! documents; the bridges' own crates hold the translations' text.

use std::path::{Path, PathBuf};

const STORE: &str = r#"{"store": "Corner Books", "books": [
 {"title": "The Histories", "author": "Herodotus", "price": 22.5, "stock": 3, "tags": ["war", "travel"]},
 {"title": "Don Quixote", "author": "Cervantes", "price": 10, "stock": 0, "tags": []},
 {"title": "Candide", "author": "Voltaire", "stock": 5, "note": ""},
 {"title": "The Divine Comedy", "author": "Dante", "price": null, "stock": 2, "note": "verse"}
], "clerk": {"name": "Ines", "id": 7}}"#;

const SHELF: &str = r#"<library>
  <shelf id="a">
    <book><title>The Iliad</title><price>12</price></book>
    <book><title>The Odyssey</title><price></price></book>
  </shelf>
  <shelf id="b">
    <book><title>Candide <em>annotated</em> edition</title><price>7.5</price></book>
    <book><title>Hamlet</title><price>9</price></book>
  </shelf>
</library>"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-translators-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("store.json"), STORE).unwrap();
    std::fs::write(dir.join("shelf.xml"), SHELF).unwrap();
    dir
}

/// Whether the run answered, its output's lines, its diagnostics.
fn qua(dir: &Path, args: &[&str]) -> (bool, Vec<String>, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

/// The conditions of jq's `select`, each with the titles jq keeps:
/// Candide has no price, Dante's is null, Quixote's stock is 0 and
/// Candide's note is "". (The read alone dropped 0 and ""; `!=`, `<` and
/// `<=` dropped the missing key and the null; a comparison with
/// `null` was refused.)
#[test]
fn jq_conditions_answer_as_jq_does() {
    let d = fixture("select");
    let all = [
        "The Histories",
        "Don Quixote",
        "Candide",
        "The Divine Comedy",
    ];
    for (cond, titles) in [
        (".stock", &all[..]),
        (".note", &["Candide", "The Divine Comedy"][..]),
        (".price", &["The Histories", "Don Quixote"][..]),
        (
            ".price != 10",
            &["The Histories", "Candide", "The Divine Comedy"][..],
        ),
        (".price == 10", &["Don Quixote"][..]),
        (".price < 10", &["Candide", "The Divine Comedy"][..]),
        (
            ".price <= 10",
            &["Don Quixote", "Candide", "The Divine Comedy"][..],
        ),
        (".price >= 10", &["The Histories", "Don Quixote"][..]),
        (".price == null", &["Candide", "The Divine Comedy"][..]),
        (".price != null", &["The Histories", "Don Quixote"][..]),
        ("10 > .price", &["Candide", "The Divine Comedy"][..]),
        (".price == .note", &[][..]),
        (".price != .note", &all[..]),
        (".price < .stock", &["Candide", "The Divine Comedy"][..]),
        (
            ".stock == 0 or .note",
            &["Don Quixote", "Candide", "The Divine Comedy"][..],
        ),
        (".title < \"M\"", &["Don Quixote", "Candide"][..]),
    ] {
        let jq = format!(".books[] | select({cond}) | .title");
        let (ok, out, err) = qua(&d, &["--jq", &jq, "store.json"]);
        assert!(ok, "{jq}: {err}");
        assert_eq!(out, titles, "{jq}");
    }
}

/// A slice is one array in jq and one list here; `[]` after it opens
/// the array again, in the path as after a pipe, and the answer is
/// the stream of the items (jq 1.8.2 prints two lines for
/// `.books[1:3][].title`). The slice's box stayed on the opened form
/// of the path, which answered one list.
#[test]
fn an_opened_jq_slice_is_a_stream() {
    let d = fixture("slice");
    let list = [r#"@("Don Quixote"; "Candide")"#];
    for (jq, answer) in [
        (".books[1:3][].title", &["Don Quixote", "Candide"][..]),
        (".books[1:3][] | .title", &["Don Quixote", "Candide"][..]),
        (".books | .[1:3][].title", &["Don Quixote", "Candide"][..]),
        (".books[:2][].title", &["The Histories", "Don Quixote"][..]),
        (".books[-2:][].stock", &["5", "2"][..]),
        (".books[1:3] | map(.title)", &list[..]),
        ("[.books[1:3][].title]", &list[..]),
        (".books[1:3] | length", &["2"][..]),
    ] {
        let (ok, out, err) = qua(&d, &["--jq", jq, "store.json"]);
        assert!(ok, "{jq}: {err}");
        assert_eq!(out, answer, "{jq}");
    }
}

/// jq's extremes are by its order of all values, which Quarb's `sort`
/// keeps: null is the least, and texts have a least and a greatest.
/// (`min` answered the least number past a null, and `max` of texts
/// null.) `keys` has no exact form: of an array jq answers its
/// indices from zero.
#[test]
fn jq_extremes_and_keys() {
    let d = fixture("extremes");
    for (jq, answer) in [
        ("[.books[].price] | min", "null"),
        ("[.books[].price] | max", "22.5"),
        ("[.books[].title] | min", "Candide"),
        ("[.books[].title] | max", "The Histories"),
        ("[.books[].stock] | min", "0"),
    ] {
        let (ok, out, err) = qua(&d, &["--jq", jq, "store.json"]);
        assert!(ok, "{jq}: {err}");
        assert_eq!(out, [answer], "{jq}");
    }
    let (ok, out, err) = qua(&d, &["--jq", ".books | keys", "store.json"]);
    assert!(!ok, "{out:?}");
    assert_eq!(
        err.trim_end(),
        "error KEYS_NOT_TRANSLATED (jq): keys: of an array jq answers the indices from zero, \
         where Quarb names the items from one (an object's keys agree). Or pass --lenient: \
         qua man KEYS_NOT_TRANSLATED"
    );
    let (ok, out, err) = qua(&d, &["--jq", "--lenient", ".clerk | keys", "store.json"]);
    assert!(ok, "{err}");
    // (jq's `keys` answers one array: one list, ruling 2026-11-24)
    assert_eq!(out, [r#"@("id"; "name")"#]);
    assert!(
        err.contains(
            "warning LENIENT_TRANSLATION (jq): keys: of an array jq answers the indices from \
             zero"
        ),
        "{err}"
    );
}

/// XPath counts a position on an abbreviated `//` within each parent,
/// and a function over `text()` reads the first text node; `sum` is
/// NaN there where an element holds no number. (`//book[1]` was the
/// first book of the document; `contains(text(), …)` held when any
/// run did; `sum` answered as if the empty element were not there.)
#[test]
fn xpath_positions_text_and_sum() {
    let d = fixture("xpath");
    let titles = |x: &str| {
        let (ok, out, err) = qua(&d, &["--xpath", x, "shelf.xml"]);
        assert!(ok, "{x}: {err}");
        out
    };
    let book = |shelf: usize, n: usize| format!("/library/shelf[{shelf}]/book[{n}]/title");
    assert_eq!(titles("//book[1]/title"), [book(1, 1), book(2, 1)]);
    assert_eq!(titles("//book[last()]/title"), [book(1, 2), book(2, 2)]);
    assert_eq!(
        titles("//book[position() < 2]/title"),
        [book(1, 1), book(2, 1)]
    );
    assert_eq!(titles("//shelf/book[1]/title"), [book(1, 1), book(2, 1)]);
    // the first text node of the annotated title is "Candide "
    assert_eq!(
        titles("//title[contains(text(), \"edition\")]"),
        Vec::<String>::new()
    );
    assert_eq!(
        titles("//title[contains(text(), \"Candide\")]"),
        [book(2, 1)]
    );
    assert_eq!(
        titles("//title[starts-with(text(), \"The\")]"),
        [book(1, 1), book(1, 2)]
    );
    let (ok, out, err) = qua(&d, &["--xpath", "sum(//price)", "shelf.xml"]);
    assert!(!ok, "{out:?}");
    assert_eq!(
        err.trim_end(),
        "error SUM_NOT_TRANSLATED (xpath): sum: XPath's sum is NaN where an element holds no \
         number, where Quarb's sum leaves it out. Or pass --lenient: qua man SUM_NOT_TRANSLATED"
    );
    let (ok, out, err) = qua(&d, &["--xpath", "--lenient", "sum(//price)", "shelf.xml"]);
    assert!(ok, "{err}");
    assert_eq!(out, ["28.5"]);
    assert!(
        err.contains("warning LENIENT_TRANSLATION (xpath): sum: XPath's sum is NaN"),
        "{err}"
    );
}

/// Four books of one shelf: the last has an empty `id` and an empty
/// `shelf`, and the page counts are written three ways.
const FOUR: &str = r#"<shelf><book id="b1" pages="512" shelf="alpha"><title>Iliad</title></book><book id="b2" pages="0512" shelf="mu"><title>Odyssey</title></book><book id="b3" pages="512.0" shelf="omega"><title>Aeneid</title></book><book id="" pages="320" shelf=""><title>Inferno</title></book></shelf>"#;

/// Three forms the XPath bridge wrote inexactly or could not run
/// (lang's review of the guides, 2026-11-28), each now xmllint's
/// answer over the four books:
/// - an attribute alone holds for an empty one (`[@id]` was written
///   as the bare read, which asks for a truthy value);
/// - an order against a literal that writes a number compares the
///   numbers, and answers nothing for a text that writes none (the
///   quoted literal ordered such a text as text);
/// - `starts-with` under a position: the query the bridge writes
///   opens with a group and holds a regex literal, which the lexer
///   read as one regex from the group's parenthesis on.
#[test]
fn xpath_presence_numeric_order_and_a_group_before_a_regex() {
    let d = fixture("xpath-exact");
    std::fs::write(d.join("four.xml"), FOUR).unwrap();
    for (xpath, pages) in [
        ("//book[@id]/@pages", &["512", "0512", "512.0", "320"][..]),
        ("//book[@shelf]/@pages", &["512", "0512", "512.0", "320"]),
        ("//book[not(@id)]/@pages", &[]),
        ("//book[@pages > \"400\"]/@pages", &["512", "0512", "512.0"]),
        ("//book[@pages <= \"400\"]/@pages", &["320"]),
        ("//book[@shelf > \"400\"]/@pages", &[]),
        ("//book[starts-with(@id, \"b\")][1]/@pages", &["512"]),
    ] {
        let (ok, out, err) = qua(&d, &["--xpath", xpath, "four.xml"]);
        assert!(ok, "{xpath}: {err}");
        assert_eq!(out, pages, "{xpath}");
    }
    // the form the bridge writes for the last, run as a query
    let (ok, out, err) = qua(&d, &["(/*)*/book[::id == (/^b/)][1]::pages", "four.xml"]);
    assert!(ok, "{err}");
    assert_eq!(out, ["512"]);
}
