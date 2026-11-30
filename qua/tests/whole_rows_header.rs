//! The header a list of records takes from a file (spec: Tables, rows
//! and their header; the user's ruling of 2026-11-29, relayed by
//! lang: "Mend C in the next bundle"). Rows that are whole rows of a
//! file with a header of its own carry the file's header in the
//! file's order, a cell null where the field is empty: the ruling of
//! 2026-11-06, which stands. A record written in the query or
//! projected from a row takes no header from the file.
//!
//! The list asked the node its THREAD stood on for a header, whatever
//! made the records: a literal at a query's head took the lone
//! mount's header (the head's thread stands on the root), and a
//! record projected from a row took every column it had not asked
//! for, null (lang's finding of 2026-11-28, from a guide).
use std::path::{Path, PathBuf};
use std::process::Command;

fn fixture() -> PathBuf {
    let test = std::thread::current()
        .name()
        .unwrap_or("t")
        .replace(':', "-");
    let dir = std::env::temp_dir().join(format!("quarb-wholerows-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // the second column is empty in every row
    std::fs::write(dir.join("hdr.csv"), "a,b,c,d\n1,,x,p\n2,,y,q\n3,,x,r\n").unwrap();
    dir
}

fn header(dir: &Path, query: &str) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_qua"))
        .current_dir(dir)
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .args([query, "hdr.csv"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{query}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

const FILE: &str = "@(:a<*; int>; :b<*; text>; :c<*; text>; :d<*; text>)";

#[test]
fn whole_rows_carry_the_files_header() {
    let dir = fixture();
    // the rows as nodes, and the gathered whole rows: the empty
    // column is there, null, in the file's place
    for query in [
        "/row @| # | header",
        "/row | % @| @ | # | header",
        "/row[::a > 1] | % @| @ | # | header",
        // through a slice, a sort, a subcontext
        "/row | % @| @ | $_[..2] | # | header",
        "/row | % @| @ @| sort_by(:c) | # | header",
        "^ | (/row | % @| @) | # | header",
    ] {
        assert_eq!(header(&dir, query), FILE, "{query}");
    }
    assert_eq!(
        header(&dir, "/row | % @| @ | #"),
        "#(@(a; b; c; d);\n  %(1; null; \"x\"; \"p\");\n  %(2; null; \"y\"; \"q\");\n  \
         %(3; null; \"x\"; \"r\"))"
    );
    // a grouped reduction of the gathered rows reads them as before
    assert_eq!(
        header(&dir, "/row | % @| @ | count(--by=:c)"),
        "#(@(c; count);\n  %(\"x\"; 2);\n  %(\"y\"; 1))"
    );
}

#[test]
fn a_record_written_or_projected_takes_no_header() {
    let dir = fixture();
    for (query, columns) in [
        // projected from a row: the columns asked for, in the order
        // asked
        (
            "/row | %(::a; ::c) @| @ | # | header",
            "@(:a<*; int>; :c<*; text>)",
        ),
        (
            "/row | %(::c; ::a; ::d) @| @ | # | header",
            "@(:c<*; text>; :a<*; int>; :d<*; text>)",
        ),
        // every field the row has, by name: a projection still
        (
            "/row | %(::a; ::c; ::d) @| @ | # | header",
            "@(:a<*; int>; :c<*; text>; :d<*; text>)",
        ),
        (
            "/row | %(::a; ::c) @| @ | $_[..2] | # | header",
            "@(:a<*; int>; :c<*; text>)",
        ),
        (
            "/row[1] | @(%(::a; ::c)) | # | header",
            "@(:a<*; int>; :c<*; text>)",
        ),
        // written in the query, at its head, the file mounted beside
        (
            r#"= @(%(a = 1; c = "x")) | # | header"#,
            "@(:a<*; int>; :c<*; text>)",
        ),
        (
            r#"= @(%(a = 1; c = "x")) | $_[..1] | # | header"#,
            "@(:a<*; int>; :c<*; text>)",
        ),
        // (a key the file lacks never took it)
        (
            r#"= @(%(a = 1; z = "x")) | # | header"#,
            "@(:a<*; int>; :z<*; text>)",
        ),
    ] {
        assert_eq!(header(&dir, query), columns, "{query}");
    }
}
