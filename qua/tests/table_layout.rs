//! The text reading of a table is laid out as the table's spans say,
//! and `| #` over it answers what `| #` answers over the format's
//! own tree (the user's ruling of 2026-12-03, AS44, relayed by lang;
//! the Readings, "Tables Denormalize into Lists"). Four faults of
//! the text reading on 0.76.0:
//!
//! - the paragraphs of one cell were glued, "sailornarrator" (so on
//!   the structural level too);
//! - a cell after a spanning cell was named by the next header by
//!   count, and a spanning cell stood in one column of `| #`;
//! - a table with a header row and row headers took each row's
//!   header for the label of the cell after it, and the cells after
//!   that for the columns one to their left;
//! - a table of labeled rows read as one half-empty row per label,
//!   and lost every data cell of a row but the first.

use std::path::{Path, PathBuf};

const TABLES: &str = r#"<!doctype html><html><body>
<table><caption>Two paragraphs in a cell</caption>
<tr><th>Name</th><th>Role</th></tr>
<tr><td>Ishmael</td><td><p>sailor</p><p>narrator</p></td></tr>
</table>
<table><caption>A spanning cell</caption>
<tr><th>Name</th><th>Role</th><th>Note</th></tr>
<tr><td>Ahab</td><td>captain</td><td>one leg</td></tr>
<tr><td colspan="2">Queequeg</td><td>harpooner</td></tr>
</table>
<table><caption>A row span</caption>
<tr><th>Ship</th><th>Name</th><th>Role</th></tr>
<tr><td rowspan="2">Pequod</td><td>Ahab</td><td>captain</td></tr>
<tr><td>Starbuck</td><td>mate</td></tr>
</table>
<table><caption>A header row and row headers</caption>
<tr><th></th><th>1850</th><th>1851</th></tr>
<tr><th>Pequod</th><td>3</td><td>1</td></tr>
<tr><th>Rachel</th><td>2</td><td>4</td></tr>
</table>
<table><caption>A header of two rows</caption>
<thead><tr><th rowspan="2">Ship</th><th colspan="2">Whales</th></tr>
<tr><th>1850</th><th>1851</th></tr></thead>
<tbody><tr><td>Pequod</td><td>3</td><td>1</td></tr></tbody>
</table>
<table><caption>Headers in the rows</caption>
<tr><th>Ship</th><td>Pequod</td><td>Rachel</td></tr>
<tr><th>Port</th><td>Nantucket</td><td>Nantucket</td></tr>
</table>
</body></html>
"#;

/// Tables of labeled rows, and what is none.
const LABELED: &str = r#"<!doctype html><html><body>
<table><tr><th colspan="2">Pequod</th></tr>
<tr><th>Ship</th><td>Pequod</td></tr>
<tr><th colspan="2">Voyage</th></tr>
<tr><th>Port</th><td>Nantucket</td></tr>
<tr><th>Year</th><td>1851</td></tr></table>
<table><tr><th>Ship</th><td>Pequod</td><td></td><td>Rachel</td></tr>
<tr><th>Port</th><td>Nantucket</td><td>New Bedford</td><td>Nantucket</td></tr></table>
<table><tr><th>Ship</th><td>Pequod</td></tr>
<tr><th>Ship</th><td>Rachel</td></tr>
<tr><th>Port</th><td>Nantucket</td></tr></table>
<table><tr><th>Ship</th><td></td></tr>
<tr><th>Port</th><td>Nantucket</td></tr></table>
<table><tr><th>Ship</th><td></td></tr>
<tr><th>Port</th><td></td></tr></table>
<table><tr><th>Ship</th><td>Pequod</td></tr>
<tr><td>Rachel</td><td>Nantucket</td></tr></table>
<table><tr><th></th><td>Pequod</td></tr>
<tr><th>Port</th><td>Nantucket</td></tr></table>
</body></html>
"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-tablelayout-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("crew.html"), TABLES).unwrap();
    std::fs::write(dir.join("ships.html"), LABELED).unwrap();
    dir
}

/// `qua` over a query and a target: standard output, lines joined
/// by one space.
fn ok(dir: &Path, query: &str, target: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args([query, target])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{query} {target}: {err}");
    assert_eq!(err, "", "{query} {target}");
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The five tables that have a header row: one answer on both
/// levels.
#[test]
fn the_text_reading_answers_what_the_structural_reading_answers() {
    let d = fixture("levels");
    for (n, table) in [
        (1, r#"#(@(Name; Role); %("Ishmael"; "sailor narrator"))"#),
        (
            2,
            r#"#(@(Name; Role; Note); %("Ahab"; "captain"; "one leg"); %("Queequeg"; "Queequeg"; "harpooner"))"#,
        ),
        (
            3,
            r#"#(@(Ship; Name; Role); %("Pequod"; "Ahab"; "captain"); %("Pequod"; "Starbuck"; "mate"))"#,
        ),
        (
            4,
            r#"#(@(""; "1850"; "1851"); %("Pequod"; 3; 1); %("Rachel"; 2; 4))"#,
        ),
        (5, r#"#(@(Ship; "1850"; "1851"); %("Pequod"; 3; 1))"#),
    ] {
        assert_eq!(
            ok(&d, &format!("//table[{n}] | #"), "crew.html"),
            table,
            "table {n}, the format's own tree"
        );
        assert_eq!(
            ok(&d, &format!("//*<tabula>[{n}] | #"), "text:crew.html"),
            table,
            "table {n}, the text reading"
        );
    }
    // the row headers are the index on both levels
    for (query, target) in [
        ("//table[4] | # | :::index", "crew.html"),
        ("//*<tabula>[4] | # | :::index", "text:crew.html"),
    ] {
        assert_eq!(
            ok(&d, query, target),
            r#"@("Pequod"; "Rachel")"#,
            "{target}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// The cells as nodes: a cell is named by the column it stands in,
/// a spanning cell by the first of its columns, and a row's header
/// is a cell of its own under the first column.
#[test]
fn a_cell_is_named_by_the_column_it_stands_in() {
    let d = fixture("cells");
    let cells = |n: usize| {
        ok(
            &d,
            &format!("//*<tabula>[{n}]//*<cell>::"),
            "text:crew.html",
        )
    };
    assert_eq!(cells(1), "Name: Ishmael Role: sailor narrator");
    // Queequeg spans Name and Role, and harpooner is the Note
    assert_eq!(
        cells(2),
        "Name: Ahab Role: captain Note: one leg Name: Queequeg Note: harpooner"
    );
    // the second row's cells stand after the column Pequod fills
    assert_eq!(
        cells(3),
        "Ship: Pequod Name: Ahab Role: captain Name: Starbuck Role: mate"
    );
    // the first header is empty, so the row headers carry no name
    assert_eq!(cells(4), "Pequod 1850: 3 1851: 1 Rachel 1850: 2 1851: 4");
    assert_eq!(
        ok(
            &d,
            "//*<tabula>[4]//*<cell>[::lemma = \"1851\"]::",
            "text:crew.html"
        ),
        "1851: 1 1851: 4"
    );
    // the last header row names the columns
    assert_eq!(cells(5), "Ship: Pequod 1850: 3 1851: 1");
    let _ = std::fs::remove_dir_all(&d);
}

/// A table of labeled rows, one with no header row whose rows open
/// with their label: every cell of a row is named by the row's
/// label, and `| #` takes the labels for the columns and each
/// column of cells for a row, over the text reading and over the
/// format's own tree alike (the user's ruling of 2026-12-03, AS53:
/// the tree read it as a headerless table, a list a row).
#[test]
fn a_table_of_labeled_rows_reads_by_its_labels() {
    let d = fixture("labeled");
    assert_eq!(
        ok(&d, "//*<tabula>[6]//*<cell>::", "text:crew.html"),
        "Ship: Pequod Ship: Rachel Port: Nantucket Port: Nantucket"
    );
    assert_eq!(
        ok(&d, "//*<tabula>[6] | #", "text:crew.html"),
        r#"#(@(Ship; Port); %("Pequod"; "Nantucket"); %("Rachel"; "Nantucket"))"#
    );
    assert_eq!(
        ok(&d, "//*<tabula>[6] | # | :Ship", "text:crew.html"),
        r#"@("Pequod"; "Rachel")"#
    );
    assert_eq!(
        ok(&d, "//table[6] | #", "crew.html"),
        r#"#(@(Ship; Port); %("Pequod"; "Nantucket"); %("Rachel"; "Nantucket"))"#
    );
    assert_eq!(
        ok(&d, "//table[6] | # | :Ship", "crew.html"),
        r#"@("Pequod"; "Rachel")"#
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// What is a table of labeled rows, by one test on both levels: no
/// header row, and every row of two or more cells is a header cell
/// with a label in it and data cells after it, one of them at least
/// with a value.
#[test]
fn the_levels_agree_on_what_a_table_of_labeled_rows_is() {
    let d = fixture("agree");
    for (n, table, what) in [
        // a row of one cell, a title or a subheading, is no part
        (
            1,
            r#"#(@(Ship; Port; Year); %("Pequod"; "Nantucket"; 1851))"#,
            "a title and a subheading",
        ),
        (
            2,
            r#"#(@(Ship; Port); %("Pequod"; "Nantucket"); %(null; "New Bedford"); %("Rachel"; "Nantucket"))"#,
            "an empty cell keeps its place",
        ),
        (
            3,
            r#"#(@(Ship; Port); %("Pequod"; "Nantucket"); %("Rachel"; null))"#,
            "a label met twice is one column",
        ),
        (
            4,
            r#"#(@(Port); %("Nantucket"))"#,
            "a label with no value is no column",
        ),
        // no label has a value, or one row is plain: a grid without
        // a header, the label the first cell of its row
        (
            5,
            r#"#(@("Ship"; null); @("Port"; null))"#,
            "no label with a value",
        ),
        (
            6,
            r#"#(@("Ship"; "Pequod"); @("Rachel"; "Nantucket"))"#,
            "a plain row",
        ),
        // an empty header cell is no label, and its row a plain row
        (
            7,
            r#"#(@(null; "Pequod"); @("Port"; "Nantucket"))"#,
            "an empty header cell",
        ),
    ] {
        assert_eq!(
            ok(&d, &format!("//table[{n}] | #"), "ships.html"),
            table,
            "table {n}, the format's own tree: {what}"
        );
        assert_eq!(
            ok(&d, &format!("//*<tabula>[{n}] | #"), "text:ships.html"),
            table,
            "table {n}, the text reading: {what}"
        );
    }
    // the cells as nodes: an empty cell is none, and a label with no
    // value stands as its own text
    assert_eq!(
        ok(&d, "//*<tabula>[2]//*<cell>::", "text:ships.html"),
        "Ship: Pequod Ship: Rachel Port: Nantucket Port: New Bedford Port: Nantucket"
    );
    assert_eq!(
        ok(&d, "//*<tabula>[4]//*<cell>::", "text:ships.html"),
        "Ship Port: Nantucket"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The writers follow: a pipe table is the table `| #` reads, a
/// spanning cell repeated, an empty cell empty.
#[test]
fn the_writer_writes_the_table_as_laid_out() {
    let d = fixture("writer");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(&d)
        .args(["//*<tabula>[2] | markdown", "text:crew.html"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim_end(),
        "A spanning cell\n\n\
         | Name | Role | Note |\n\
         |---|---|---|\n\
         | Ahab | captain | one leg |\n\
         | Queequeg | Queequeg | harpooner |"
    );
    let _ = std::fs::remove_dir_all(&d);
}
