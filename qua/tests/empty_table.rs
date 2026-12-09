//! A table with no rows keeps its header under the two grid writers
//! (lang's finding T1 of 2026-12-08, a defect of the writers that
//! 0.77.0 had too): `pretty` and `csv`, after either pipe and as
//! the tool's switches, print the columns the table has, where the
//! rows alone, none of them, gave the one column `value`. The fold
//! over the rows made it visible: over a table with no rows it
//! answers the key's columns and nothing else.
//!
//! Where the command reads the one table and a tool draws it, the
//! table's columns are handed over beside the rows
//! (`Outcome::closing`). A table that has rows prints as it did.

use std::path::{Path, PathBuf};

const ROWS_JSON: &str = r#"{"row":[
 {"Sex":"male","Class":1,"Age":22,"Fare":7.25},
 {"Sex":"female","Class":1,"Age":38,"Fare":71.5},
 {"Sex":"male","Class":2,"Age":26,"Fare":8.75},
 {"Sex":"female","Class":2,"Age":35,"Fare":53.1},
 {"Sex":"male","Class":1,"Age":null,"Fare":8.05}]}
"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-empty-table-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rows.json"), ROWS_JSON).unwrap();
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

/// The literal has its header; so have the aligned grid and the CSV,
/// after the plain pipe, after the aggregation pipe and under the
/// switches. Columns the command names are the columns, as before.
#[test]
fn a_table_with_no_rows_prints_its_header() {
    let d = fixture("a-table-with-no-rows-prints-its-header");
    held(
        &d,
        &["/row/* @| # | $_[:Fare > 900]", "rows.json"],
        "#(@(Sex; Class; Age; Fare))",
        "",
        true,
    );
    held(
        &d,
        &["/row/* @| # | $_[:Fare > 900] | pretty", "rows.json"],
        r#"Sex  Class  Age  Fare
---  -----  ---  ----"#,
        "",
        true,
    );
    held(
        &d,
        &["/row/* @| # | $_[:Fare > 900] | csv", "rows.json"],
        "Sex,Class,Age,Fare",
        "",
        true,
    );
    held(
        &d,
        &["/row/* @| # | $_[:Fare > 900] @| pretty", "rows.json"],
        r#"Sex  Class  Age  Fare
---  -----  ---  ----"#,
        "",
        true,
    );
    held(
        &d,
        &["/row/* @| # | $_[:Fare > 900] @| csv", "rows.json"],
        "Sex,Class,Age,Fare",
        "",
        true,
    );
    held(
        &d,
        &[
            "/row/* @| # | $_[:Fare > 900] @| csv(Sex; Fare)",
            "rows.json",
        ],
        "Sex,Fare",
        "",
        true,
    );
    held(
        &d,
        &["--pretty", "/row/* @| # | $_[:Fare > 900]", "rows.json"],
        r#"Sex  Class  Age  Fare
---  -----  ---  ----"#,
        "",
        true,
    );
    held(
        &d,
        &["--csv", "/row/* @| # | $_[:Fare > 900]", "rows.json"],
        "Sex,Class,Age,Fare",
        "",
        true,
    );
    held(
        &d,
        &[
            "/row/* @| # | $_[:Fare > 900] |{:Sex} count | csv",
            "rows.json",
        ],
        "Sex",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The same writers over a table that has rows, and the two cases with
/// no header to print: a table with no column, and a stream of no
/// records, which is no table.
#[test]
fn a_table_with_rows_prints_as_before() {
    let d = fixture("a-table-with-rows-prints-as-before");
    held(
        &d,
        &["/row/*[..2] @| # | pretty", "rows.json"],
        r#"Sex     Class  Age   Fare
------  -----  ---  -----
male        1   22   7.25
female      1   38  71.5"#,
        "",
        true,
    );
    held(
        &d,
        &["/row/*[..2] @| # @| csv", "rows.json"],
        r#"Sex,Class,Age,Fare
male,1,22,7.25
female,1,38,71.5"#,
        "",
        true,
    );
    held(
        &d,
        &["--csv", "/row/*[..2] @| #", "rows.json"],
        r#"Sex,Class,Age,Fare
male,1,22,7.25
female,1,38,71.5"#,
        "",
        true,
    );
    held(
        &d,
        &["= #() | pretty"],
        r#"value
-----"#,
        "",
        true,
    );
    held(
        &d,
        &["/row/*[::Fare > 900] | %(::Sex) @| csv", "rows.json"],
        "value",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}
