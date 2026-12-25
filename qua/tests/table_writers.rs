//! `| markdown` and `| html` draw a table value (the user's ruling
//! of 2026-12-08, AS168; spec: The node serializers): the pipe table
//! and the table element, by the writer that writes a table of a
//! document, so that the Markdown reading reads back the table
//! `| markdown` wrote. Until 0.78 a table value was written in its
//! Quarb form. With them, two more of the day's rulings on tables:
//! `rank --average` (AS164) and the minus item that names a table's
//! index, refused (AS154).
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
    let dir =
        std::env::temp_dir().join(format!("quarb-table-writers-{}-{tag}", std::process::id()));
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

/// The header row, the delimiter row and a row a row; a null is an
/// empty cell and a vertical bar in a cell takes a backslash; the index
/// column is a column like the others, first; no alignment is written.
#[test]
fn markdown_draws_a_table_value() {
    let d = fixture("markdown-draws-a-table-value");
    held(
        &d,
        &["/books/row @| # | markdown", "books=books.csv"],
        r#"| id | title | author | year | shelf |
|---|---|---|---|---|
| war | War and Peace | tolstoy | 1869 | C1 |
| karenina | Anna Karenina | tolstoy | 1877 | C1 |
| sawyer | The Adventures of Tom Sawyer | twain | 1876 | C2 |
| finn | Adventures of Huckleberry Finn | twain | 1884 | C2 |"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/row @| # | #(:title; :year) | markdown",
            "books=books.csv",
        ],
        r#"| title | year |
|---|---|
| War and Peace | 1869 |
| Anna Karenina | 1877 |
| The Adventures of Tom Sawyer | 1876 |
| Adventures of Huckleberry Finn | 1884 |"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/row @| # | #(-i=:id) | #(:title) | markdown",
            "books=books.csv",
        ],
        r#"| id | title |
|---|---|
| war | War and Peace |
| karenina | Anna Karenina |
| sawyer | The Adventures of Tom Sawyer |
| finn | Adventures of Huckleberry Finn |"#,
        "",
        true,
    );
    held(
        &d,
        &[r#"= #(@(a; b); %(1; null); %("x|y"; 2.5)) | markdown"#],
        r#"| a | b |
|---|---|
| 1 |  |
| x\|y | 2.5 |"#,
        "",
        true,
    );
    held(
        &d,
        &["= #(%(1; 2); %(3; 4)) | markdown"],
        r#"|  |  |
|---|---|
| 1 | 2 |
| 3 | 4 |"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The table element, a thead where the table has a header and the rows
/// in a tbody; the marks of HTML in a cell are escaped.
#[test]
fn html_draws_a_table_value() {
    let d = fixture("html-draws-a-table-value");
    held(
        &d,
        &[
            "/books/row @| # | #(:title; :year) | html",
            "books=books.csv",
        ],
        r#"<table>
<thead>
<tr><th>title</th><th>year</th></tr>
</thead>
<tbody>
<tr><td>War and Peace</td><td>1869</td></tr>
<tr><td>Anna Karenina</td><td>1877</td></tr>
<tr><td>The Adventures of Tom Sawyer</td><td>1876</td></tr>
<tr><td>Adventures of Huckleberry Finn</td><td>1884</td></tr>
</tbody>
</table>"#,
        "",
        true,
    );
    held(
        &d,
        &[r#"= #(@(a; b); %(1; null); %("x<y"; 2.5)) | html"#],
        r#"<table>
<thead>
<tr><th>a</th><th>b</th></tr>
</thead>
<tbody>
<tr><td>1</td><td></td></tr>
<tr><td>x&lt;y</td><td>2.5</td></tr>
</tbody>
</table>"#,
        "",
        true,
    );
    held(
        &d,
        &["= #(%(1; 2); %(3; 4)) | html"],
        r#"<table>
<tbody>
<tr><td>1</td><td>2</td></tr>
<tr><td>3</td><td>4</td></tr>
</tbody>
</table>"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The header and the delimiter row, a thead and an empty tbody.
#[test]
fn a_table_with_no_rows_is_its_header() {
    let d = fixture("a-table-with-no-rows-is-its-header");
    held(
        &d,
        &[
            r#"/books/row @| # | $_[:year = "9999"] | markdown"#,
            "books=books.csv",
        ],
        r#"| id | title | author | year | shelf |
|---|---|---|---|---|"#,
        "",
        true,
    );
    held(
        &d,
        &[
            r#"/books/row @| # | $_[:year = "9999"] | html"#,
            "books=books.csv",
        ],
        r#"<table>
<thead>
<tr><th>id</th><th>title</th><th>author</th><th>year</th><th>shelf</th></tr>
</thead>
<tbody>
</tbody>
</table>"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A record and a list of records are no tables: each is written in its
/// output form. After the aggregation pipe the two writers are refused,
/// as before.
#[test]
fn what_is_no_table_is_written_as_before() {
    let d = fixture("what-is-no-table-is-written-as-before");
    held(
        &d,
        &[r#"= %(a = 1; b = "x|y") | markdown"#],
        r#"%(a = 1; b = "x|y")"#,
        "",
        true,
    );
    held(
        &d,
        &["= @(%(a = 1); %(a = 2)) | markdown"],
        "%(a = 1), %(a = 2)",
        "",
        true,
    );
    held(&d, &["= %(a = 1) | html"], "<p>%(a = 1)</p>", "", true);
    held(
        &d,
        &["/books/row @| # @| markdown", "books=books.csv"],
        "",
        "error SYNTAX (query): parse error: 'markdown' takes one value at a time: write '| markdown' (at character 20)",
        false,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Under `--average` equal values share the mean of the ranks they
/// would take in turn, a float always; `--desc` counts from the
/// greatest; a value the list does not hold has the rank it would take
/// alone; a null has none. Without the switch the least is shared, as
/// before.
#[test]
fn rank_average_shares_the_mean() {
    let d = fixture("rank-average-shares-the-mean");
    held(
        &d,
        &["= @(7; 8; 8; 9) | rank(--average)"],
        "@(1.0; 2.5; 2.5; 4.0)",
        "",
        true,
    );
    held(
        &d,
        &["= @(7; 8; 8; 9) | rank(--average --desc)"],
        "@(4.0; 2.5; 2.5; 1.0)",
        "",
        true,
    );
    held(
        &d,
        &["= @(7; 8; 8; 8; 9) | rank(--average)"],
        "@(1.0; 3.0; 3.0; 3.0; 5.0)",
        "",
        true,
    );
    held(
        &d,
        &["= @(30; 10; 30; null; 20) | rank(--average)"],
        "@(3.5; 1.0; 3.5; null; 2.0)",
        "",
        true,
    );
    held(
        &d,
        &["= 30 | rank(@(10; 30; 30; 50); --average)"],
        "2.5",
        "",
        true,
    );
    held(
        &d,
        &["= 20 | rank(@(10; 30; 50); --average)"],
        "2.0",
        "",
        true,
    );
    held(
        &d,
        &["/books/row | ::shelf @| rank(--average)", "books=books.csv"],
        r#"1.5
1.5
3.5
3.5"#,
        "",
        true,
    );
    held(&d, &["= @(7; 8; 8; 9) | rank"], "@(1; 2; 2; 4)", "", true);
    held(
        &d,
        &["= @(7; 8; 8; 9) | rank(-a)"],
        "",
        "error SYNTAX (query): parse error: 'rank' has no option '-a'; the signature: rank{value}(list?; -d|--desc --average) / rank{stream}(-d|--desc --average) (at character 26)",
        false,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The star is the data columns and a projector keeps the index beside
/// them, so the item has nothing to leave out; with the role dropped
/// the column is left out as any other.
#[test]
fn a_minus_item_that_names_the_index_is_refused() {
    let d = fixture("a-minus-item-that-names-the-index-is-refused");
    held(
        &d,
        &[
            "/books/row @| # | #(-i=:id) | #(:*; -:id)",
            "books=books.csv",
        ],
        "",
        "error REFUSED (query): refused: '-:id' leaves a column out of ':*', and 'id' is the table's index, which ':*' does not hold and a projector keeps: drop the role first ('| # | #(:*; -:id)')",
        false,
    );
    held(
        &d,
        &[
            "/books/row @| # | #(-i=:id) | # | #(:*; -:id) | header",
            "books=books.csv",
        ],
        "@(:title<*; text>; :author<*; text>; :year<*; int>; :shelf<*; text>)",
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/row @| # | #(-i=:id) | #(:*; -:shelf) | header",
            "books=books.csv",
        ],
        "@(:id<*; text>; :title<*; text>; :author<*; text>; :year<*; int>)",
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/row @| # | #(-i=@(:author; :id)) | #(:*; -:author)",
            "books=books.csv",
        ],
        "",
        "error REFUSED (query): refused: '-:author' leaves a column out of ':*', and 'author' is a level of the table's index, which ':*' does not hold and a projector keeps: drop the role first ('| # | #(:*; -:author)')",
        false,
    );
    let _ = std::fs::remove_dir_all(&d);
}
