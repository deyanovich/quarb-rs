//! The provenance mends of 0.78 that lang's stress test of 2026-12-07
//! asked for (findings P1 and P4 to P7; spec: Provenance of a Value).
//! A capture keeps the origins of the text it was matched in. A
//! session value keeps the origins it was filed with. `:%origin:id`
//! is the node's own `:id` under a model's role. A reduction that
//! hands back one of its inputs, as `max`, `min`, `first` and `last`
//! do, keeps that input's origins and no other's, on the plain pipe
//! as after `@|`: over what `--of=` read, over a list held as one
//! value, and over the members read inside a fold's record. A record
//! made of two keeps each field's part, and `values` the part of
//! each value.
//!
//! Each line under a result is a datum's address, the node and the
//! property read from it; every value is what the tool printed.

use std::path::{Path, PathBuf};

const BOOKS_CSV: &str = r#"id,title,author,year,shelf
war,War and Peace,tolstoy,1869,C1
karenina,Anna Karenina,tolstoy,1877,C1
sawyer,The Adventures of Tom Sawyer,twain,1876,C2
finn,Adventures of Huckleberry Finn,twain,1884,C2
"#;

const AUTHORS_CSV: &str = r#"id,name,born
tolstoy,Leo Tolstoy,1828
twain,Mark Twain,1835
"#;

const REFS_MODEL: &str = r#"node /library/book: /books/*;
node /writers/author: /authors/*;
ref /books/*::author --> /writers/author[::id = $];
"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-prov-winner-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("books.csv"), BOOKS_CSV).unwrap();
    std::fs::write(dir.join("authors.csv"), AUTHORS_CSV).unwrap();
    std::fs::write(dir.join("refs.model"), REFS_MODEL).unwrap();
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

/// In a step's predicate, after a pipe, and in the conditional's
/// pattern arm; the named groups likewise.
#[test]
fn a_capture_keeps_the_origins_of_its_subject() {
    let d = fixture("a-capture-keeps-the-origins-of-its-subject");
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            r#"/books/row[4][::title == (/of (\w+)/)] | $1"#,
            "books=books.csv",
        ],
        r#"Huckleberry
    /books/row[4]::title"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            r#"/books/row[4]::title | [$_ == (/of (\w+)/)] | $1"#,
            "books=books.csv",
        ],
        r#"Huckleberry
    /books/row[4]::title"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            r#"/books/row[4]::title | ($_ ?= (/of (?<who>\w+)/) ? %+ : null)"#,
            "books=books.csv",
        ],
        r#"%(who = "Huckleberry")
    /books/row[4]::title"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            r#"/books/row[4]::title | ($_ ?= (/of (?<who>\w+)/) ? %+:who : null)"#,
            "books=books.csv",
        ],
        r#"Huckleberry
    /books/row[4]::title"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            r#"/books/row[4] | %(t = ::title; w = (::title ?= (/of (\w+)/) ? $1 : null); y = ::year)"#,
            "books=books.csv",
        ],
        r#"%(t = "Adventures of Huckleberry Finn"; w = "Huckleberry"; y = "1884")
    t  /books/row[4]::title
    w  /books/row[4]::title
    y  /books/row[4]::year"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A value filed and read back in the run answers the origins it was
/// filed with, a table its rows' parts.
#[test]
fn a_session_value_keeps_its_origins() {
    let d = fixture("a-session-value-keeps-its-origins");
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/row[4]::title | ,t | $,t",
            "books=books.csv",
        ],
        r#"Adventures of Huckleberry Finn
    /books/row[4]::title"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/row[3..4] | %(::title; ::year) @| # | ,t | $,t",
            "books=books.csv",
        ],
        r#"#(@(title; year);
  %("The Adventures of Tom Sawyer"; 1876);
  %("Adventures of Huckleberry Finn"; 1884))
    [1]:title  /books/row[3]::title
    [1]:year   /books/row[3]::year
    [2]:title  /books/row[4]::title
    [2]:year   /books/row[4]::year"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `:%origin:id` anchors back on the node the value was read from: it
/// is the `:id` the node answers, under a model's role as on the mount.
#[test]
fn the_origin_id_is_the_nodes_id_under_a_role() {
    let d = fixture("the-origin-id-is-the-nodes-id-under-a-role");
    held(
        &d,
        &[
            "--reproducible",
            "--model",
            "refs.model",
            "//book[4] | %(same = (:id = :%origin:id); p = :path; l = :provenance)",
            "books=books.csv",
            "authors=authors.csv",
        ],
        r#"%(same = true; p = "/row[4]"; l = "?/books/row[4]")"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--model",
            "refs.model",
            "//book[4]::title | (!$_:%origin:id) | ::title",
            "books=books.csv",
            "authors=authors.csv",
        ],
        "Adventures of Huckleberry Finn",
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "/books/row[4] | %(same = (:id = :%origin:id))",
            "books=books.csv",
        ],
        "%(same = true)",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `--of=` on the plain pipe: the cells the expression read on each
/// input, and the winner's alone for `max` and `min`.
#[test]
fn a_reduction_of_an_expression_names_what_it_read() {
    let d = fixture("a-reduction-of-an-expression-names-what-it-read");
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/row | % @| @ | sum(--of=:year<int>)",
            "books=books.csv",
        ],
        r#"7506
    /books/row[1]::year;/books/row[2]::year;/books/row[3]::year;/books/row[4]::year"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/row | % @| @ | max(--of=:year<int>)",
            "books=books.csv",
        ],
        r#"1884
    /books/row[4]::year"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/row | % @| @ | min(--of=:year<int>)",
            "books=books.csv",
        ],
        r#"1869
    /books/row[1]::year"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/row @| # | sum(--of=:year)",
            "books=books.csv",
        ],
        r#"7506
    /books/row[1];/books/row[2];/books/row[3];/books/row[4]"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `max`, `min`, `first` and `last` over a list with a part an item
/// answer the item's origins; `median` and `sum` every input's.
#[test]
fn a_list_held_as_one_value_keeps_the_winner() {
    let d = fixture("a-list-held-as-one-value-keeps-the-winner");
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/row::year<int> @| @ | max",
            "books=books.csv",
        ],
        r#"1884
    /books/row[4]::year"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/row::year<int> @| @ | min",
            "books=books.csv",
        ],
        r#"1869
    /books/row[1]::year"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/row::year<int> @| @ | first",
            "books=books.csv",
        ],
        r#"1869
    /books/row[1]::year"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/row::year<int> @| @ | last",
            "books=books.csv",
        ],
        r#"1884
    /books/row[4]::year"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/row::year<int> @| @ | median",
            "books=books.csv",
        ],
        r#"1876.5
    /books/row[1]::year;/books/row[2]::year;/books/row[3]::year;/books/row[4]::year"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/row::year<int> @| @ | sum",
            "books=books.csv",
        ],
        r#"7506
    /books/row[1]::year;/books/row[2]::year;/books/row[3]::year;/books/row[4]::year"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `(::year<int> | max)` in an aggregate's record and in a fold's
/// record reads the members and answers the winner's cell, as the bare
/// fold does; `sum` and a list read answer every member's, the list a
/// part a member.
#[test]
fn a_member_read_in_a_folds_record_keeps_the_winner() {
    let d = fixture("a-member-read-in-a-folds-record-keeps-the-winner");
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/row @| %(n = count; m = (::year<int> | max); f = (::title | first); s = (::year<int> | sum))",
            "books=books.csv",
        ],
        r#"%(n = 4; m = 1884; f = "War and Peace"; s = 7506)
    n  /books/row[1];/books/row[2];/books/row[3];/books/row[4]
    m  /books/row[4]::year
    f  /books/row[1]::title
    s  /books/row[1]::year;/books/row[2]::year;/books/row[3]::year;/books/row[4]::year"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/row | .g(::author) @|{.g} %($.g; m = (::year<int> | max); t = (::title | last))",
            "books=books.csv",
        ],
        r#"%(g = "tolstoy"; m = 1877; t = "Anna Karenina")
    g  /books/row[1]::author;/books/row[2]::author
    m  /books/row[2]::year
    t  /books/row[2]::title
%(g = "twain"; m = 1884; t = "Adventures of Huckleberry Finn")
    g  /books/row[3]::author;/books/row[4]::author
    m  /books/row[4]::year
    t  /books/row[4]::title"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/row @| %(l = (::year<int>))",
            "books=books.csv",
        ],
        r#"%(l = @(1869; 1877; 1876; 1884))
    l[1]  /books/row[1]::year
    l[2]  /books/row[2]::year
    l[3]  /books/row[3]::year
    l[4]  /books/row[4]::year"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/row @| .m(::year<int> | max) | $.m",
            "books=books.csv",
        ],
        r#"1884
    /books/row[4]::year"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `a ++ b` of two records and of a record and a row, `++?` and `++!`
/// on a field both name, and `values` of a record.
#[test]
fn a_record_of_two_keeps_each_fields_part() {
    let d = fixture("a-record-of-two-keeps-each-fields-part");
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/row[2] | %(::title) ++ %(n = 1)",
            "books=books.csv",
        ],
        r#"%(title = "Anna Karenina"; n = 1)
    title  /books/row[2]::title
    n"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/row[2] | %(::title; ::year) ++ %(::shelf)",
            "books=books.csv",
        ],
        r#"%(title = "Anna Karenina"; year = "1877"; shelf = "C1")
    title  /books/row[2]::title
    year   /books/row[2]::year
    shelf  /books/row[2]::shelf"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/row[2] | .a%(::title; ::year) | .b%(year = ^/books/row[4]::year; ::shelf) | $.a ++? $.b",
            "books=books.csv",
        ],
        r#"%(title = "Anna Karenina"; year = "1877"; shelf = "C1")
    title  /books/row[2]::title
    year   /books/row[2]::year
    shelf  /books/row[2]::shelf"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/row[2] | .a%(::title; ::year) | .b%(year = ^/books/row[4]::year; ::shelf) | $.a ++! $.b",
            "books=books.csv",
        ],
        r#"%(title = "Anna Karenina"; year = "1884"; shelf = "C1")
    title  /books/row[2]::title
    year   /books/row[4]::year
    shelf  /books/row[2]::shelf"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/row[2] | %(::title; ::year) | values",
            "books=books.csv",
        ],
        r#"@("Anna Karenina"; "1877")
    [1]  /books/row[2]::title
    [2]  /books/row[2]::year"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}
