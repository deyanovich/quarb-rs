//! `--pretty` prints what `@| pretty` prints (the user's ruling of
//! 2026-11-26 on the articles' review A16: "the flag follows the
//! command"; spec: Output Commands). The flag drew the plain grid,
//! every column left-aligned and a float as it stands, where the
//! command rounds a float for the drawing and right-aligns a numeric
//! column on its decimal point.

use std::path::{Path, PathBuf};

fn dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-pretty-flag-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("shelf.csv"),
        "title,author,pages,price\n\
         Iliad,Homer,704,12.5\n\
         Anna Karenina,Tolstoy,474,7\n\
         Histories,Herodotus,716,22.75\n\
         Odyssey,Homer,,9.125\n\
         Aeneid,Virgil,12345,1234.5\n",
    )
    .unwrap();
    dir
}

/// What a run prints, byte for byte; it answers and says nothing
/// beside the answer.
fn printed(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("QUARB_OFFLINE", "localhost")
        .current_dir(dir)
        .args(args)
        .arg("shelf.csv")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{args:?}: {err}");
    assert_eq!(err.trim(), "", "{args:?}");
    String::from_utf8(out.stdout).unwrap()
}

const RECORDS: &str = "/row | %(::title; pages = (::pages | number); price = (::price | number))";

/// The flag and the command, byte for byte, on what a query prints:
/// records, scalars, a table (drawn by `| pretty` and by a closing
/// `@| pretty` alike), records that hold a list and a record, a float
/// longer than the drawing's digits, nothing at all.
#[test]
fn the_pretty_flag_prints_what_the_command_prints() {
    let d = dir("pairs");
    for (flagged, commanded) in [
        (RECORDS.to_string(), format!("{RECORDS} @| pretty")),
        (
            "/row | (::price | number)".to_string(),
            "/row | (::price | number) @| pretty".to_string(),
        ),
        (
            "/row::title".to_string(),
            "/row::title @| pretty".to_string(),
        ),
        (
            format!("{RECORDS} @| #"),
            format!("{RECORDS} @| # | pretty"),
        ),
        (
            format!("{RECORDS} @| #"),
            format!("{RECORDS} @| # @| pretty"),
        ),
        (
            "/row | %(::title; l = @(1; 2.5); r = %(a = 1))".to_string(),
            "/row | %(::title; l = @(1; 2.5); r = %(a = 1)) @| pretty".to_string(),
        ),
        (
            "/row | %(::title; r = (::price | number) div 3)".to_string(),
            "/row | %(::title; r = (::price | number) div 3) @| pretty".to_string(),
        ),
        (
            "/row[::pages > 99999]::title".to_string(),
            "/row[::pages > 99999]::title @| pretty".to_string(),
        ),
    ] {
        let flag = printed(&d, &["--pretty", &flagged]);
        assert_eq!(flag, printed(&d, &[&commanded]), "{flagged}");
    }
    // what both print: the numbers on their point, the text left, a
    // missing number an empty cell
    assert_eq!(
        printed(&d, &["--pretty", RECORDS]),
        "title          pages     price\n\
         -------------  -----  --------\n\
         Iliad            704    12.5\n\
         Anna Karenina    474     7\n\
         Histories        716    22.75\n\
         Odyssey                  9.125\n\
         Aeneid         12345  1234.5\n"
    );
    assert_eq!(
        printed(&d, &["--pretty", "/row | (::price | number)"]),
        "   value\n\
         --------\n\
         \x20 12.5\n\
         \x20  7\n\
         \x20 22.75\n\
         \x20  9.125\n\
         1234.5\n"
    );
    // `--csv` is as it was
    assert_eq!(
        printed(
            &d,
            &[
                "--csv",
                "/row[..2] | %(::title; price = (::price | number))"
            ]
        ),
        "title,price\nIliad,12.5\nAnna Karenina,7\n"
    );
}

/// A node with no projection is drawn as its locator, by the flag and
/// by the closing commands alike, where no column is named (the
/// user's ruling of 2026-11-26: "The commands draw a bare node as its
/// locator where no column is named, as the plain output and the flag
/// do. The flag and the command then agree in every shape"). Under
/// `@| pretty` and `@| csv` a bare node was null, as in a reduction,
/// and the column a run of empty cells. Named columns read a node as
/// the record of the columns asked, as they did; a bare node is still
/// null in a reduction.
#[test]
fn a_bare_node_is_drawn_as_its_locator() {
    let d = dir("nodes");
    let locators = "value\n-------\n/row[1]\n/row[2]\n";
    assert_eq!(printed(&d, &["/row[..2]"]), "/row[1]\n/row[2]\n");
    assert_eq!(printed(&d, &["--pretty", "/row[..2]"]), locators);
    assert_eq!(printed(&d, &["/row[..2] @| pretty"]), locators);
    assert_eq!(
        printed(&d, &["--locale", "de-DE", "/row[..2] @| pretty"]),
        locators
    );
    let csv = "value\n/row[1]\n/row[2]\n";
    assert_eq!(printed(&d, &["--csv", "/row[..2]"]), csv);
    assert_eq!(printed(&d, &["/row[..2] @| csv"]), csv);
    // named columns: the node as the record of the columns asked
    // (a CSV's cells are text, so the column stays left)
    assert_eq!(
        printed(&d, &["/row[..2] @| pretty(title; pages)"]),
        "title          pages\n-------------  -----\nIliad          704\nAnna Karenina  474\n"
    );
    // a reduction reads a bare node as null, as it did
    assert_eq!(printed(&d, &["/row[..2] @| count"]), "2\n");
}

/// Under an output locale the flag and the closing command are both
/// the tool's to draw, and draw alike; the numeric column aligns on
/// the mark the locale writes. (The grid split a cell on the point
/// always: under `de-DE` a column of `12,5` stood right-aligned as
/// text, and with grouping `12.345` broke at its thousands.) A table
/// under the closing command is drawn as without a locale (it was
/// refused, "rows: a frame 5×3 is a table"). Under `--grouping` a
/// float of the column is grouped as a whole number of it is (the
/// grid left `1234,5` beside `12.345`).
#[test]
fn under_a_locale_the_column_aligns_on_the_locales_mark() {
    let d = dir("locale");
    for locale in [
        &["--locale", "de-DE"][..],
        &["--locale", "de-DE", "--grouping"][..],
    ] {
        for (flagged, commanded) in [
            (RECORDS.to_string(), format!("{RECORDS} @| pretty")),
            (
                format!("{RECORDS} @| #"),
                format!("{RECORDS} @| # @| pretty"),
            ),
        ] {
            let mut flag = locale.to_vec();
            flag.extend(["--pretty", flagged.as_str()]);
            let mut command = locale.to_vec();
            command.push(commanded.as_str());
            assert_eq!(
                printed(&d, &flag),
                printed(&d, &command),
                "{locale:?} {flagged}"
            );
        }
    }
    // a precision written as an expression is read where the tool
    // draws (under a locale the table was drawn with six digits: the
    // stand-in the tool rendered from was no `pretty` to the rule
    // that reads the option)
    let thirds = "/row[..2] | %(::title; r = (::price | number) div 3)";
    let computed = printed(
        &d,
        &[
            "--locale",
            "de-DE",
            &format!("{thirds} @| pretty(--precision=0 + 1)"),
        ],
    );
    assert_eq!(
        computed,
        printed(
            &d,
            &["--locale", "de-DE", &format!("{thirds} @| pretty(-p=1)")]
        )
    );
    assert_eq!(
        computed,
        "title            r\n-------------  ---\nIliad          4,2\nAnna Karenina  2,3\n"
    );
    assert_eq!(
        printed(&d, &["--locale", "de-DE", "--pretty", RECORDS]),
        "title          pages     price\n\
         -------------  -----  --------\n\
         Iliad            704    12,5\n\
         Anna Karenina    474     7\n\
         Histories        716    22,75\n\
         Odyssey                  9,125\n\
         Aeneid         12345  1234,5\n"
    );
    assert_eq!(
        printed(
            &d,
            &["--locale", "de-DE", "--grouping", "--pretty", RECORDS]
        ),
        "title           pages      price\n\
         -------------  ------  ---------\n\
         Iliad             704     12,5\n\
         Anna Karenina     474      7\n\
         Histories         716     22,75\n\
         Odyssey                    9,125\n\
         Aeneid         12.345  1.234,5\n"
    );
    assert_eq!(
        printed(
            &d,
            &["--locale", "en-US", "--grouping", "--pretty", RECORDS]
        ),
        "title           pages      price\n\
         -------------  ------  ---------\n\
         Iliad             704     12.5\n\
         Anna Karenina     474      7\n\
         Histories         716     22.75\n\
         Odyssey                    9.125\n\
         Aeneid         12,345  1,234.5\n"
    );
}
