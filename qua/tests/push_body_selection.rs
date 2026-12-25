//! A push body that ends on the nodes a thread command keeps is
//! refused at parse (the user's ruling of 2026-12-08, IM14; spec:
//! Subcontext Bodies, "a thread command at the body's end keeps
//! nodes as a path does"). Such a body filed the number of the
//! nodes left: `.last(/deploys/row @| max_by(::ts))` held 1, and
//! `$.last::version` read a property on a number.
//!
//! Every value held here is what the tool printed when the work was
//! built, read against the spec's sections before it was kept.

use std::path::{Path, PathBuf};

const BOOKS_CSV: &str = r#"id,title,author,year,shelf
war,War and Peace,tolstoy,1869,C1
karenina,Anna Karenina,tolstoy,1877,C1
sawyer,The Adventures of Tom Sawyer,twain,1876,C2
finn,Adventures of Huckleberry Finn,twain,1884,C2
"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-push-body-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("books.csv"), BOOKS_CSV).unwrap();
    dir
}

/// Standard output without its last line end, standard error
/// trimmed, and whether the run succeeded.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .env_remove("QUARB_TRACK")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

/// One run held to what it printed, what it said and how it ended.
fn held(dir: &Path, args: &[&str], out: &str, err: &str, good: bool) {
    assert_eq!(
        qua(dir, args),
        (out.to_string(), err.to_string(), good),
        "{args:?}"
    );
}

/// Every thread command: the ones with a key, the keyless ones, with a
/// count and without, and under a fold by a regula. The text prints the
/// command as the query wrote it, with the two ways out.
#[test]
fn a_body_that_ends_on_selected_nodes_is_refused() {
    let d = fixture("a-body-that-ends-on-selected-nodes-is-refused");
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row @| max_by(::year)) | $.x",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: a push body ends in a value, and this one ends on the nodes that '@| max_by(::year)' keeps: read a value on them after it ('@| max_by(::year) | ::name'), or keep the nodes themselves ('@| max_by(::year) | $$_') (at character 51)",
        false,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row @| min_by(::year)) | $.x",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: a push body ends in a value, and this one ends on the nodes that '@| min_by(::year)' keeps: read a value on them after it ('@| min_by(::year) | ::name'), or keep the nodes themselves ('@| min_by(::year) | $$_') (at character 51)",
        false,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row @| top(2; ::year)) | $.x",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: a push body ends in a value, and this one ends on the nodes that '@| top(2; ::year)' keeps: read a value on them after it ('@| top(2; ::year) | ::name'), or keep the nodes themselves ('@| top(2; ::year) | $$_') (at character 51)",
        false,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row @| bottom(2; ::year)) | $.x",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: a push body ends in a value, and this one ends on the nodes that '@| bottom(2; ::year)' keeps: read a value on them after it ('@| bottom(2; ::year) | ::name'), or keep the nodes themselves ('@| bottom(2; ::year) | $$_') (at character 54)",
        false,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row @| sort_by(::year)) | $.x",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: a push body ends in a value, and this one ends on the nodes that '@| sort_by(::year)' keeps: read a value on them after it ('@| sort_by(::year) | ::name'), or keep the nodes themselves ('@| sort_by(::year) | $$_') (at character 52)",
        false,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row @| unique_by(::author)) | $.x",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: a push body ends in a value, and this one ends on the nodes that '@| unique_by(::author)' keeps: read a value on them after it ('@| unique_by(::author) | ::name'), or keep the nodes themselves ('@| unique_by(::author) | $$_') (at character 56)",
        false,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row @| first) | $.x",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: a push body ends in a value, and this one ends on the nodes that '@| first' keeps: read a value on them after it ('@| first | ::name'), or keep the nodes themselves ('@| first | $$_') (at character 42)",
        false,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row @| last(2)) | $.x",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: a push body ends in a value, and this one ends on the nodes that '@| last(2)' keeps: read a value on them after it ('@| last(2) | ::name'), or keep the nodes themselves ('@| last(2) | $$_') (at character 44)",
        false,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row @| sort) | $.x",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: a push body ends in a value, and this one ends on the nodes that '@| sort' keeps: read a value on them after it ('@| sort | ::name'), or keep the nodes themselves ('@| sort | $$_') (at character 41)",
        false,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row @| unique) | $.x",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: a push body ends in a value, and this one ends on the nodes that '@| unique' keeps: read a value on them after it ('@| unique | ::name'), or keep the nodes themselves ('@| unique | $$_') (at character 43)",
        false,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row @| reverse) | $.x",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: a push body ends in a value, and this one ends on the nodes that '@| reverse' keeps: read a value on them after it ('@| reverse | ::name'), or keep the nodes themselves ('@| reverse | $$_') (at character 44)",
        false,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row | .a(::author) @|{.a} max_by(::year)) | $.x",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: a push body ends in a value, and this one ends on the nodes that '@|{.a} max_by(::year)' keeps: read a value on them after it ('@|{.a} max_by(::year) | ::name'), or keep the nodes themselves ('@|{.a} max_by(::year) | $$_') (at character 70)",
        false,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A draw keeps nodes as the other thread commands do (the user's
/// ruling of 2026-12-19, AS172: "(a) as recommended"): a body that
/// ends in `@| sample` or `@| shuffle` is refused with the same text,
/// with a count, with none, and under a fold. Such a body filed one
/// null for each node the draw kept, with no word. A draw over values
/// files them as before.
#[test]
fn a_body_that_ends_in_a_draw_is_refused() {
    let d = fixture("a-body-that-ends-in-a-draw-is-refused");
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row @| sample(2)) | $.x",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: a push body ends in a value, and this one ends on the nodes that '@| sample(2)' keeps: read a value on them after it ('@| sample(2) | ::name'), or keep the nodes themselves ('@| sample(2) | $$_') (at character 46)",
        false,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row @| sample) | $.x",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: a push body ends in a value, and this one ends on the nodes that '@| sample' keeps: read a value on them after it ('@| sample | ::name'), or keep the nodes themselves ('@| sample | $$_') (at character 43)",
        false,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row @| shuffle) | $.x",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: a push body ends in a value, and this one ends on the nodes that '@| shuffle' keeps: read a value on them after it ('@| shuffle | ::name'), or keep the nodes themselves ('@| shuffle | $$_') (at character 44)",
        false,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row | .a(::author) @|{.a} sample) | $.x",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: a push body ends in a value, and this one ends on the nodes that '@|{.a} sample' keeps: read a value on them after it ('@|{.a} sample | ::name'), or keep the nodes themselves ('@|{.a} sample | $$_') (at character 62)",
        false,
    );
    // over values the draw files what it drew, and a value read on
    // the nodes it kept is a value
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row::shelf @| sample(4) @| sort @| unique) | $.x",
            "books=books.csv",
        ],
        WANT_DRAWN,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row @| sample(2) | ::title) | $.x | count",
            "books=books.csv",
        ],
        "2",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// What `$.x` prints for the shelves drawn whole, sorted and told
/// apart: taken from the tool.
const WANT_DRAWN: &str = r#"@("C1"; "C2")"#;

/// The two ways out the refusal names: a projection after the command
/// files a value, and the node's reference the node itself, which a
/// property is then read through.
#[test]
fn a_value_read_after_the_selection_answers() {
    let d = fixture("a-value-read-after-the-selection-answers");
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row @| max_by(::year) | ::title) | $.x",
            "books=books.csv",
        ],
        "Adventures of Huckleberry Finn",
        r#"warning NUMBERS_AS_TEXT (max_by(::year)): 4 texts that write numbers were ordered as texts (the first: "1869" and "1877"): a text is a text to a command that orders or tells apart; read them as numbers with a type on the read, '::age<int>', or with '--as=number'; '--as=text' says that the texts are meant as they are written. Spell it another way: qua man NUMBERS_AS_TEXT"#,
        true,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row @| max_by(::year) | $$_) | $.x::title",
            "books=books.csv",
        ],
        "Adventures of Huckleberry Finn",
        r#"warning NUMBERS_AS_TEXT (max_by(::year)): 4 texts that write numbers were ordered as texts (the first: "1869" and "1877"): a text is a text to a command that orders or tells apart; read them as numbers with a type on the read, '::age<int>', or with '--as=number'; '--as=text' says that the texts are meant as they are written. Spell it another way: qua man NUMBERS_AS_TEXT"#,
        true,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row @| top(2; ::year) | ::title) | $.x",
            "books=books.csv",
        ],
        r#"@("Adventures of Huckleberry Finn"; "Anna Karenina")"#,
        r#"warning NUMBERS_AS_TEXT (top(2; ::year)): 4 texts that write numbers were ordered as texts (the first: "1869" and "1877"): a text is a text to a command that orders or tells apart; read them as numbers with a type on the read, '::age<int>', or with '--as=number'; '--as=text' says that the texts are meant as they are written. Spell it another way: qua man NUMBERS_AS_TEXT"#,
        true,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row @| first | $$_) | $.x | :path",
            "books=books.csv",
        ],
        "/row[1]",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Where the threads hold values before the command, the command
/// selects among values and the body files one: nothing is refused.
#[test]
fn a_body_that_holds_values_before_the_selection_answers() {
    let d = fixture("a-body-that-holds-values-before-the-selection-answers");
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row::year @| last) | $.x",
            "books=books.csv",
        ],
        "1884",
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row::year @| max_by($_)) | $.x",
            "books=books.csv",
        ],
        "1884",
        r#"warning NUMBERS_AS_TEXT (max_by($_)): 4 texts that write numbers were ordered as texts (the first: "1869" and "1877"): a text is a text to a command that orders or tells apart; read them as numbers with a type on the read, '::age<int>', or with '--as=number'; '--as=text' says that the texts are meant as they are written. Spell it another way: qua man NUMBERS_AS_TEXT"#,
        true,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row | ::author @| unique) | $.x",
            "books=books.csv",
        ],
        r#"@("tolstoy"; "twain")"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row @| count) | $.x",
            "books=books.csv",
        ],
        "4",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A plain step, a bracket after the aggregation pipe and `collapse`
/// keep their own refusal.
#[test]
fn navigation_at_a_bodys_end_is_refused_as_before() {
    let d = fixture("navigation-at-a-bodys-end-is-refused-as-before");
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row[1]) | $.x",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: a push body ends in a value, and this one ends in navigation: project it ('.x(/manager::name)'), reduce it over the pipe ('.x(/members/* @| count)'), or mark the node itself ('/manager | .x') (at character 36)",
        false,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row @| [1]) | $.x",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: a push body ends in a value, and this one ends in navigation: project it ('.x(/manager::name)'), reduce it over the pipe ('.x(/members/* @| count)'), or mark the node itself ('/manager | .x') (at character 40)",
        false,
    );
    held(
        &d,
        &[
            "/books/row[1] | .x(^/books/row @| collapse) | $.x",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: a push body ends in a value, and this one ends in navigation: project it ('.x(/manager::name)'), reduce it over the pipe ('.x(/members/* @| count)'), or mark the node itself ('/manager | .x') (at character 45)",
        false,
    );
    let _ = std::fs::remove_dir_all(&d);
}
