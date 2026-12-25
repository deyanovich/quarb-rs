//! A record keeps one part per field and a list one per item (spec:
//! Provenance of a Value), wherever the value is built and however
//! it is read back. Until 0.78 this held for a field of a record
//! built after a pipe and nowhere else (lang's findings S8 and S9 of
//! 2026-12-04): an item read back from a gathered list, a field of a
//! pushed record, a record or a list built at an expression's head, a
//! record inside a record and a row of a table folded from records
//! all answered the origins of the whole.
//!
//! Each line of an answer is a datum's address, the node and the
//! property read from it (the user's ruling of 2026-12-05, D5.2).

use std::path::{Path, PathBuf};

const SHELF: &str = r#"{"books":[
  {"title":"The Iliad","year":-750},
  {"title":"Candide","year":1759},
  {"title":"Emma","year":1815}
]}"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-parts-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("shelf.json"), SHELF).unwrap();
    dir
}

/// The command line of a run. A query that opens with an expression
/// head reads no source, and the tool tells of one named beside it
/// (SOURCE_UNREAD): such a query is run with none, the sources that
/// follow it on the line left out.
fn command_line<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let head = |a: &&str| {
        let a = a.trim_start();
        a.starts_with('=')
            || ((a.starts_with("def ") || a.starts_with("macro ")) && quarb::opens_with_head(a))
    };
    // (an environment is no source: `sh=shell:`, `u=exec:DIR`)
    let environment = |a: &str| a.contains("=shell:") || a.contains("=exec:");
    match args.iter().rposition(head) {
        Some(query) if args[query + 1..].iter().all(|a| !a.starts_with('-')) => {
            let mut line = args[..=query].to_vec();
            line.extend(args[query + 1..].iter().copied().filter(|a| environment(a)));
            line
        }
        _ => args.to_vec(),
    }
}

/// Standard output trimmed, with nothing on standard error.
fn qua(dir: &Path, query: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(command_line(&["--reproducible", query, "s=shelf.json"]))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{query}: {err}");
    assert_eq!(err, "", "{query}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn an_item_read_back_has_its_own_origins() {
    let d = fixture("item");
    // nodes gathered with nothing projected: each item is null and
    // its origin its node. The gathering is told since 0.80 (spec:
    // `par:not-a-value`, a command that reads the topics of the
    // context), and the origins are as they were.
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(&d)
        .args([
            "--reproducible",
            "/s/books/* @| @ | $_[3] | :%provenance:text",
            "s=shelf.json",
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "?s:/books/3");
    assert_eq!(
        String::from_utf8_lossy(&out.stderr).trim(),
        "warning NOT_A_VALUE (pipeline): '@' reads a value: 3 threads stand on a node with \
         nothing projected (the first: /s/books/1) and are read as null; read each node as its \
         record first: '| % @| @'; else project the value first: ':: @| @'. Spell it another \
         way: qua man NOT_A_VALUE"
    );
    for (query, answer) in [
        // a gathered list: the union for the whole, its own for an item
        (
            "/s/books/*::title @| @ | :%provenance:text",
            "?s:/books/1::title;\
             s:/books/2::title;\
             s:/books/3::title",
        ),
        (
            "/s/books/*::title @| @ | $_[1] | :%provenance:text",
            "?s:/books/1::title",
        ),
        (
            "/s/books/*::title @| @ | $_[-1] | :%provenance:text",
            "?s:/books/3::title",
        ),
        // a list pushed whole, and an item of the regula
        (
            "/s/books/*::title @| @ | .l($_) | $.l[2] | :%provenance:text",
            "?s:/books/2::title",
        ),
        // a list constructor, after a pipe and pushed
        (
            "/s/books/1 | @(::title; ::year) | $_[2] | :%provenance:text",
            "?s:/books/1::year",
        ),
        (
            "/s/books/1 | .l(@(::title; ::year)) | $.l[-1] | :%provenance:text",
            "?s:/books/1::year",
        ),
        // an item that reads nothing has no origin, beside one that does
        (
            r#"/s/books/1 | @(::title; "EUR") | $_[2] | :@provenance"#,
            "@()",
        ),
    ] {
        assert_eq!(qua(&d, query), answer, "{query}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_field_read_back_has_its_own_origins() {
    let d = fixture("field");
    for (query, answer) in [
        // a pushed record: the regula read whole keeps its parts
        (
            "/s/books/1 | .r(%(t = ::title; y = ::year)) | $.r | :y:%provenance:text",
            "?s:/books/1::year",
        ),
        (
            "/s/books/1 | .r(%(t = ::title; y = ::year)) | %(a = $.r:t; b = 1) | :a:%provenance:text",
            "?s:/books/1::title",
        ),
        // a record inside a record, to any depth
        (
            "/s/books/1 | %(in = %(t = ::title; y = ::year); n = :name) | :in:y:%provenance:text",
            "?s:/books/1::year",
        ),
        (
            "/s/books/1 | %(in = %(t = ::title; y = ::year); n = :name) | :in | :t:%provenance:text",
            "?s:/books/1::title",
        ),
        // a field of an item of a gathered list of records
        (
            "/s/books/* | %(t = ::title; y = ::year) @| @ | $_[2]:y | :%provenance:text",
            "?s:/books/2::year",
        ),
        (
            "/s/books/* | %(t = ::title; y = ::year) @| @ | $_[2] | :y:%provenance:text",
            "?s:/books/2::year",
        ),
    ] {
        assert_eq!(qua(&d, query), answer, "{query}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// S9: a record or a list built at the head from path operands.
#[test]
fn a_value_built_at_the_head_keeps_its_parts() {
    let d = fixture("head");
    for (query, answer) in [
        (
            "^ | %(x = /s/books/1::title; y = /s/books/2::title) | :%provenance:text",
            "?s:/books/1::title;\
             s:/books/2::title",
        ),
        (
            "^ | %(x = /s/books/1::title; y = /s/books/2::title) | :y:%provenance:text",
            "?s:/books/2::title",
        ),
        (
            "^ | @(/s/books/1::title; /s/books/2::title) | $_[2] | :%provenance:text",
            "?s:/books/2::title",
        ),
    ] {
        assert_eq!(qua(&d, query), answer, "{query}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// A table folded from records has a list for each cell (the user's
/// ruling of 2026-12-05, AS111): the bare `| #` lays the records out
/// as rows in their order, and a row and a cell read back answer
/// their own.
#[test]
fn a_table_folded_from_records_keeps_a_part_for_each_cell() {
    let d = fixture("table");
    let rows = "/s/books/* | %(t = ::title; y = ::year) @| @ | #";
    for (read, answer) in [
        (
            "$_[2] | :%provenance:text",
            "?s:/books/2::title;\
             s:/books/2::year",
        ),
        ("$_[2]:y | :%provenance:text", "?s:/books/2::year"),
        // read as the list of its rows again
        ("@ | $_[3]:t | :%provenance:text", "?s:/books/3::title"),
    ] {
        let query = format!("{rows} | {read}");
        assert_eq!(qua(&d, &query), answer, "{query}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// A part of a table keeps its own origins (the user's ruling of
/// 2026-11-28, "what is picked carries its own origins, and what
/// decides the pick carries none", for tables: AS158, built for
/// 0.79): a column read, `cell`, a condition and a range in the
/// brackets, the table's projector and the record's. Each answered
/// every row of the table (lang's finding P2 of 2026-12-07).
#[test]
fn a_part_of_a_table_keeps_its_own_origins() {
    let d = fixture("table-parts");
    let table = "/s/books/* | %(t = ::title; y = ::year) @| #";
    for (read, answer) in [
        // a column is a list with a part a row
        ("| :t | $_[2]", "?s:/books/2::title"),
        // (so a reduction that hands one cell back names that cell)
        ("| :y | max", "?s:/books/3::year"),
        // one cell
        ("| cell(2; y)", "?s:/books/2::year"),
        ("| cell(-1; 1)", "?s:/books/3::title"),
        // the rows a condition keeps, and what is read of them: the
        // condition's own reads are none of the origins
        (
            "| $_[:y > 0]",
            "?s:/books/2::title;\
             s:/books/2::year;\
             s:/books/3::title;\
             s:/books/3::year",
        ),
        ("| $_[:y > 0] | :t | $_[1]", "?s:/books/2::title"),
        // a range of rows
        ("| $_[2..3] | $_[1]:t", "?s:/books/2::title"),
        // the projector: a column named, a column computed a row at
        // a time, the rest, a read around the row, the ordinals
        ("| #(:t; age = 2026 - :y) | $_[1]:age", "?s:/books/1::year"),
        (
            "| #(:t; age = 2026 - :y) | $_[3]",
            "?s:/books/3::title;\
             s:/books/3::year",
        ),
        (
            "| #(:*; -:y)",
            "?s:/books/1::title;\
             s:/books/2::title;\
             s:/books/3::title",
        ),
        ("| #(:t; prev = :y@[-1]) | $_[2]:prev", "?s:/books/1::year"),
        ("| #(:y; -a) | $_[2]", "?s:/books/2::year"),
    ] {
        let query = format!("{table} {read} | :%provenance:text");
        assert_eq!(qua(&d, &query), answer, "{query}");
    }
    for (query, answer) in [
        // the record's projector
        (
            "/s/books/* | %(t = ::title; y = ::year) | %(:t) | :%provenance:text",
            "?s:/books/1::title\n\
             ?s:/books/2::title\n\
             ?s:/books/3::title",
        ),
        (
            "/s/books/*[2] | %(t = ::title; y = ::year) | %(:*; n = 1) | :y | :%provenance:text",
            "?s:/books/2::year",
        ),
        // a table shape on a node reads each cell, as the record's
        // shape reads each field
        (
            "/s/books/*[1]:#(::title; ::year) | :%provenance:text",
            "?s:/books/1::title;\
             s:/books/1::year",
        ),
        (
            "/s/books/*[1]:#(::title; ::year) | :title | :%provenance:text",
            "?s:/books/1::title",
        ),
    ] {
        assert_eq!(qua(&d, query), answer, "{query}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// A list or a table that a command orders or cuts keeps the part of
/// each item it answers (the user's ruling of 2026-12-16, AS115 (b)):
/// `sort`, `reverse`, `unique`, `first` and `last` under a count, and
/// the keyed commands, `sort_by`, `top` and their kind. It had one
/// list of origins for the whole, and an item read back answered all
/// of them. A random draw still does: `sample` and `shuffle`.
#[test]
fn what_is_ordered_or_cut_keeps_its_items_origins() {
    let d = fixture("ordered");
    let list = "/s/books/*::year @| @";
    let table = "/s/books/* | %(t = ::title; y = ::year) @| #";
    let all = "?s:/books/1::year;\
               s:/books/2::year;\
               s:/books/3::year";
    for (from, read, answer) in [
        (list, "| sort | $_[1]", "?s:/books/1::year"),
        (list, "| sort(--desc) | $_[1]", "?s:/books/3::year"),
        (list, "| reverse | $_[1]", "?s:/books/3::year"),
        (list, "| sort_by(-$_) | $_[1]", "?s:/books/3::year"),
        (list, "| last(2) | $_[1]", "?s:/books/2::year"),
        (
            list,
            "| first(2)",
            "?s:/books/1::year;\
                              s:/books/2::year",
        ),
        (list, "| unique | $_[3]", "?s:/books/3::year"),
        // the whole is what it was
        (list, "| sort", all),
        // a table's rows
        (table, "| sort_by(-:y) | $_[1]:t", "?s:/books/3::title"),
        (table, "| top(1; :y) | :t", "?s:/books/3::title"),
        (
            table,
            "| sort_by(:y div 2) | $_[1]",
            "?s:/books/1::title;\
             s:/books/1::year",
        ),
        // a draw answers the list's
        (list, "| shuffle(--seed=3) | $_[1]", all),
    ] {
        let query = format!("{from} {read} | :%provenance:text");
        assert_eq!(qua(&d, &query), answer, "{query}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// The export writes each field and each item under its own line, a
/// field of a nested record too.
#[test]
fn the_export_writes_each_part_under_its_own_provenance() {
    let d = fixture("export");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(&d)
        .args([
            "--reproducible",
            "--kaiv",
            "^ | %(x = /s/books/1::title; y = /s/books/2::title)",
            "s=shelf.json",
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("?src1#books-1\nx=The Iliad\n"), "{text}");
    assert!(text.contains("?src1#books-2\ny=Candide\n"), "{text}");
    let _ = std::fs::remove_dir_all(&d);
}

/// A row read whole is one value with one origin, every property of
/// its node: the record is the node's, and a field read back from it
/// is the node's property of that name. The table folded from rows
/// or from records, `@| #`, keeps a part for each row and each cell
/// (AS111). The file's header stays the table's (ruling 2026-11-29),
/// which asks that a row read whole keep no part per field.
#[test]
fn a_row_read_whole_and_the_table_of_rows() {
    let d = std::env::temp_dir().join(format!("quarb-parts-{}-rows", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(
        d.join("lib.csv"),
        "title,genre,pages\nThe Iliad,epic,560\nThe Odyssey,epic,430\nCandide,novel,130\n",
    )
    .unwrap();
    let run = |query: &str| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
            .env("QUARB_LOCALE", "C")
            .current_dir(&d)
            .args(["--reproducible", query, "lib.csv"])
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        assert!(out.status.success(), "{query}: {err}");
        assert_eq!(err, "", "{query}");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    for (query, answer) in [
        ("/row[2] | % | :%provenance:text", "?lib:/row[2]"),
        (
            "/row[2] | % | :title:%provenance:text",
            "?lib:/row[2]::title",
        ),
        (
            "/row[2] | % | .r($_) | $.r:genre | :%provenance:text",
            "?lib:/row[2]::genre",
        ),
        // the table of rows, and of records
        (
            "/row @| # | :%provenance:text",
            "?lib:/row[1];\
                                           lib:/row[2];\
                                           lib:/row[3]",
        ),
        ("/row @| # | $_[2] | :%provenance:text", "?lib:/row[2]"),
        (
            "/row @| # | $_[2]:title | :%provenance:text",
            "?lib:/row[2]::title",
        ),
        (
            "/row | %(::title; ::pages) @| # | $_[3]:pages | :%provenance:text",
            "?lib:/row[3]::pages",
        ),
        (
            "/row | % @| @ | # | $_[1]:genre | :%provenance:text",
            "?lib:/row[1]::genre",
        ),
        // the file's header is the table's, as before
        (
            "/row[..2] | % @| @ | #",
            "#(@(title; genre; pages);\n  %(\"The Iliad\"; \"epic\"; 560);\n  %(\"The Odyssey\"; \"epic\"; 430))",
        ),
    ] {
        assert_eq!(run(query), answer, "{query}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// An ordinal read on a record answers the origins of the field AT
/// the place (spec: Provenance of a Value, "a record keeps one part
/// per field and a list one per item"). Until 0.80 the place was
/// looked up as a name: a record with a field named `0` answered that
/// field's origins for its first, and any other record the origins of
/// the whole (the review of 2026-12-17, evaluation B4).
#[test]
fn an_ordinal_read_on_a_record_has_its_fields_origins() {
    let d = fixture("ordinal");
    let mut wrong = Vec::new();
    for (query, want) in [
        (
            r#"/s/books/1 | %(a = ::title; "0" = ::year) | $_[1] | :%provenance:text"#,
            "?s:/books/1::title",
        ),
        (
            r#"/s/books/1 | %(a = ::title; "0" = ::year) | $_[2] | :%provenance:text"#,
            "?s:/books/1::year",
        ),
        (
            "/s/books/1 | %(a = ::title; b = ::year) | $_[2] | :%provenance:text",
            "?s:/books/1::year",
        ),
        (
            "/s/books/1 | %(a = ::title; b = ::year) | $_[-1] | :%provenance:text",
            "?s:/books/1::year",
        ),
        (
            "/s/books/1 | %(a = ::title; b = ::year) | $_[1] | :%provenance:text",
            "?s:/books/1::title",
        ),
        // a list, as before
        (
            "/s/books/1 | @(::title; ::year) | $_[2] | :%provenance:text",
            "?s:/books/1::year",
        ),
    ] {
        let got = qua(&d, query);
        if got != want {
            wrong.push(format!("{query}\n    got:  {got}\n    want: {want}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// A node held as a value and read as the record of its properties
/// is read where it stands, as the thread's own node is ("every read
/// of a node at a command records that coordinate on the value the
/// command produces"). The record was stamped with the place of the
/// thread that read it, so a book held from another thread answered
/// the first book's address (the review of 2026-12-17,
/// commands-stdlib B8).
#[test]
fn a_held_node_read_whole_is_read_where_it_stands() {
    let d = fixture("held");
    for (query, answer) in [
        (
            "/s/books/3 | .b | ^/s/books/1 | $.b | % | :%provenance:text",
            "?s:/books/3",
        ),
        (
            "/s/books/3 | .b | ^/s/books/1 | $.b | % | :title:%provenance:text",
            "?s:/books/3::title",
        ),
        // the thread's own node, as before
        (
            "/s/books/1 | % | :title:%provenance:text",
            "?s:/books/1::title",
        ),
        // a list of nodes, read as the record of their columns: each
        // where it stands
        (
            "/s/books/1 | .all(^/s/books/* | $$_ @| @) | $.all | % | :%provenance:text",
            "?s:/books/1;\
             s:/books/2;\
             s:/books/3",
        ),
    ] {
        assert_eq!(qua(&d, query), answer, "{query}");
    }
    let _ = std::fs::remove_dir_all(&d);
}
