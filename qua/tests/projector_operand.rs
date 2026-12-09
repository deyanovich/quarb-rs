//! A projector among the operands of a call after a pipe, and the
//! ampersand that writes one read once as a value.
//!
//! After a pipe a call's input is the pipe's and its items are
//! operands, a projector written bare among them too: `|
//! default(::author)` hands the node's author to `default` as a
//! value. The projector as the call's input is written with the
//! pipe, `| ::title | upper`. (The user's ruling of 2026-12-09: "go
//! ahead and withdraw the wrapped projector. We'll keep it simple and
//! rely on piping | ::tz | offset instead". The candidates of
//! 2026-12-08 told such a call as deprecated, under the code
//! PROJECTOR_OPERAND_DEPRECATED, for a reading of 0.79 that was
//! withdrawn before 0.78 was released. No run says that line.)
//!
//! `&::name` among a call's operands is the projector read once on
//! the thread, a value. It was read in a value's brackets alone, and
//! after a pipe it answers what the bare projector answers.
//!
//! Every value held here is what the tool printed when the work was
//! built, read against the ruling before it was kept.

use std::path::{Path, PathBuf};

const BOOKS_CSV: &str = r#"id,title,author,year,shelf
war,War and Peace,tolstoy,1869,C1
karenina,Anna Karenina,tolstoy,1877,C1
sawyer,The Adventures of Tom Sawyer,twain,1876,C2
finn,Adventures of Huckleberry Finn,twain,1884,C2
"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-projop-{}-{tag}", std::process::id()));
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

/// The call takes the projector's reading on its thread as the operand
/// and says nothing of it: a property, a typed read, the single colon,
/// a stage inside parentheses, and `default`, which reads its operand
/// for a null alone. The projector as the input stands before the pipe.
/// The canonical text is the call as written.
#[test]
fn a_projector_among_the_operands_is_a_value() {
    let d = fixture("a-projector-among-the-operands-is-a-value");
    held(
        &d,
        &[
            "/books/row[1..2]::shelf | levenshtein(::title)",
            "books=books.csv",
        ],
        r#"13
13"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/row[1..2]::year | round(::year<int>)",
            "books=books.csv",
        ],
        r#"1869.0
1877.0"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/row[1..2]::title | levenshtein(:name)",
            "books=books.csv",
        ],
        r#"12
12"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/row[1..2]::shelf | (::author | levenshtein(::title))",
            "books=books.csv",
        ],
        r#"13
13"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/row[1..3]::shelf | .n(null) | $.n | default(::author)",
            "books=books.csv",
        ],
        r#"tolstoy
tolstoy
twain"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/row[1..2]::title | default(::author)",
            "books=books.csv",
        ],
        r#"War and Peace
Anna Karenina"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/row[1..2] | ::title | upper", "books=books.csv"],
        r#"WAR AND PEACE
ANNA KARENINA"#,
        "",
        true,
    );
    held(
        &d,
        &["--expand", "/books/row::shelf | levenshtein(::title)"],
        "/books/row::shelf | levenshtein(::title)",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The same calls with the value marked answer the same: a property,
/// the single colon, an adapter's key and the node's own value. The
/// canonical text keeps the ampersand.
#[test]
fn the_ampersand_writes_the_value() {
    let d = fixture("the-ampersand-writes-the-value");
    held(
        &d,
        &[
            "/books/row[1..2]::shelf | levenshtein(&::title)",
            "books=books.csv",
        ],
        r#"13
13"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/row[1..2]::title | levenshtein(&:name)",
            "books=books.csv",
        ],
        r#"12
12"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/row[1..3]::shelf | .n(null) | $.n | default(&::author)",
            "books=books.csv",
        ],
        r#"tolstoy
tolstoy
twain"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/row[1..2]::title | levenshtein(&:::length)",
            "books=books.csv",
        ],
        r#"null
null"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/row[1..2]::shelf | levenshtein(&::)",
            "books=books.csv",
        ],
        r#"null
null"#,
        "",
        true,
    );
    held(
        &d,
        &["--expand", "/books/row::shelf | levenshtein(&::title)"],
        "/books/row::shelf | levenshtein(&::title)",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A call handed more operands than its command takes is refused, with
/// its remedy. A value position's call takes its first item as its
/// input: in a field, in parentheses, in a condition. A key and a body
/// are operands of their own kind: a keyed command and `map`. A regula,
/// an expression, a path that walks and a structure are operands as a
/// projector is.
#[test]
fn a_call_that_takes_no_more_and_a_value_position() {
    let d = fixture("a-call-that-takes-no-more-and-a-value-position");
    held(
        &d,
        &["/books/row[1..2] | upper(::title)", "books=books.csv"],
        "",
        "error SYNTAX (query): parse error: 'upper' takes no operand, 1 given: after a pipe its input is the pipe's, so the read stands before the pipe, '::title | upper', and inside an expression the call takes it first, '(upper(::title))'; the signature: upper{value}() (at character 33)",
        false,
    );
    held(
        &d,
        &[
            "/books/row[1..2] | %(t = upper(::title); d = default(::title; ::author))",
            "books=books.csv",
        ],
        r#"%(t = "WAR AND PEACE"; d = "War and Peace")
%(t = "ANNA KARENINA"; d = "Anna Karenina")"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/row[1..2] | (upper(::title))", "books=books.csv"],
        r#"WAR AND PEACE
ANNA KARENINA"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/row[round(::year<int>) > 1870]::title",
            "books=books.csv",
        ],
        r#"Anna Karenina
The Adventures of Tom Sawyer
Adventures of Huckleberry Finn"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/row[1..3] @| sort_by(::year) | ::title",
            "books=books.csv",
        ],
        r#"War and Peace
The Adventures of Tom Sawyer
Anna Karenina"#,
        r#"warning NUMBERS_AS_TEXT (sort_by(::year)): 3 texts that write numbers were ordered as texts (the first: "1869" and "1877"): a text is a text to a command that orders or tells apart; read them as numbers with a type on the read, '::age<int>', or with '--as=number'; '--as=text' says that the texts are meant as they are written. Spell it another way: qua man NUMBERS_AS_TEXT"#,
        true,
    );
    held(
        &d,
        &[
            "/books/row[1..2]::title | .a(::author) | default($.a)",
            "books=books.csv",
        ],
        r#"War and Peace
Anna Karenina"#,
        "",
        true,
    );
    held(
        &d,
        &[
            r#"/books/row[1..2]::title | default(::author ++ "!")"#,
            "books=books.csv",
        ],
        r#"War and Peace
Anna Karenina"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/row[1..2]::title | default(^::title)",
            "books=books.csv",
        ],
        r#"War and Peace
Anna Karenina"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/row[1..2]::title | default(%(a = ::author))",
            "books=books.csv",
        ],
        r#"War and Peace
Anna Karenina"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// In a record's field and in a condition the form is refused, and
/// the refusal names the two places where it is read. A typed read and
/// a held key are not dereferenced in 0.78. As the first item of a call
/// in a value position it is refused too: there the first item is the
/// call's input, which is written bare.
#[test]
fn where_the_ampersand_does_not_stand() {
    let d = fixture("where-the-ampersand-does-not-stand");
    held(
        &d,
        &["/books/row[1..2] | %(a = &::author)", "books=books.csv"],
        "",
        "error SYNTAX (query): parse error: '&::author' is read once for a value's brackets, where an ordinal stands: 'v[&::author]', 'v[&::author + 1]', 'v[..(&::author)]', and for an operand of a call, 'round(&::author)'. In a condition of such brackets the projection written bare reads the thread's node already, 'v[$_ = ::author]'. At a step and after a pipe the form is not read: push the value first, '| .n(::author)', and write '[$.n]' (at character 26)",
        false,
    );
    held(
        &d,
        &[
            "/books/row[1..2] | [&::year = 1869]::title",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: '&::year' is read once for a value's brackets, where an ordinal stands: 'v[&::year]', 'v[&::year + 1]', 'v[..(&::year)]', and for an operand of a call, 'round(&::year)'. In a condition of such brackets the projection written bare reads the thread's node already, 'v[$_ = ::year]'. At a step and after a pipe the form is not read: push the value first, '| .n(::year)', and write '[$.n]' (at character 21)",
        false,
    );
    held(
        &d,
        &[
            "/books/row[1..2]::year | round(&::year<int>)",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: '<' glued to what follows is the sibling step; the comparison is spaced: '::x < 3' (at character 39)",
        false,
    );
    held(
        &d,
        &[
            r#"/books/row[1..2]::title | levenshtein(&::("author"))"#,
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: '&': the ampersand dereferences one projection of the thread's own node, '&::name' (at character 39)",
        false,
    );
    held(
        &d,
        &[
            "/books/row[1..2] | %(d = levenshtein(&::title))",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: 'levenshtein(&::title)': the ampersand marks a value among a call's operands, and the first item of a call in a value position is its input, which is written bare: 'levenshtein(::title)'. After a pipe the input is the pipe's and the value stands, '| levenshtein(&::title)' (at character 47)",
        false,
    );
    held(
        &d,
        &[
            "/books/row[1..2] | (levenshtein(&::title; ::author))",
            "books=books.csv",
        ],
        "",
        "error SYNTAX (query): parse error: 'levenshtein(&::title)': the ampersand marks a value among a call's operands, and the first item of a call in a value position is its input, which is written bare: 'levenshtein(::title)'. After a pipe the input is the pipe's and the value stands, '| levenshtein(&::title)' (at character 52)",
        false,
    );
    let _ = std::fs::remove_dir_all(&d);
}
