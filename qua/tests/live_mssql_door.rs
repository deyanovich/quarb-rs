//! SQL Server's plan door, live: a plan's tables, columns and column
//! types are held against the catalog before its statement runs, as
//! SQLite's, MySQL's, PostgreSQL's and DuckDB's are. Nothing was
//! asked before a statement there: the server finds a name by its
//! collation, without regard to case by default, so a column or a
//! table the query spells in another case was answered where the
//! scan finds no such property, and `max` over a column was left to
//! the scan for want of its type.
//!
//! The tests need a server: `scripts/test-dbs.sh up` starts one in a
//! local container with the music fixture, and `QUARB_MSSQL` names
//! it (`~/.local/share/quarb/test-dbs/env.sh`). Without the variable
//! each test passes with nothing asked.

/// Standard output and what `--diagnostics=info` said, the target
/// left out of both; `None` where no server is named.
fn qua(query: &str) -> Option<(String, String)> {
    let target = std::env::var("QUARB_MSSQL").ok()?;
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .args(["--diagnostics=info", query, &target])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let clean = |bytes: &[u8]| {
        String::from_utf8_lossy(bytes)
            .replace(&target, "<target>")
            .trim()
            .to_string()
    };
    Some((clean(&out.stdout), clean(&out.stderr)))
}

#[test]
fn a_name_in_another_case_is_the_scans_to_find() {
    let Some((out, err)) = qua("/albums/*[::Year > 1920]::title") else {
        return;
    };
    assert_eq!(out, "", "{err}");
    assert!(
        err.contains("the query names Year, which the catalog does not list under that spelling"),
        "{err}"
    );
    let (out, err) = qua("/Albums/*::title @| count").unwrap();
    assert_eq!(out, "0", "{err}");
    assert!(
        err.contains("the query names the table Albums, which the catalog does not list"),
        "{err}"
    );
    // as written, the plan runs
    let (out, err) = qua("/albums/*[::year > 1920]::title").unwrap();
    assert_eq!(out, "Mikrokosmos\nQuartets", "{err}");
    assert!(
        err.contains("info PUSHED (query): pushdown: SELECT"),
        "{err}"
    );
}

#[test]
fn a_reducer_is_pushed_over_a_number_and_scanned_over_a_text() {
    let Some((out, err)) = qua("/albums/*::year @| max") else {
        return;
    };
    assert_eq!(out, "1939", "{err}");
    assert!(
        err.contains("pushdown: SELECT MAX(albums.year) FROM albums"),
        "{err}"
    );
    let (out, err) = qua("/artists/*::name @| max").unwrap();
    assert_eq!(out, "null", "{err}");
    assert!(err.contains("info TYPE_NOT_PUSHED (query)"), "{err}");
}

/// A text set equal to a text is narrowed by the server, whose
/// collation keeps every row the engine keeps, and checked again by
/// the engine; against a number column the server would be asked to
/// convert the text, and the scan answers.
#[test]
fn a_text_equality_is_narrowed_and_checked_again() {
    let Some((out, err)) = qua("/albums/*[::title = \"Quartets\"]::year") else {
        return;
    };
    assert_eq!(out, "1928", "{err}");
    assert!(
        err.contains("partial pushdown: WHERE albums.title = 'Quartets' on albums"),
        "{err}"
    );
    // the collation's equal is not the engine's
    let (out, err) = qua("/albums/*[::title = \"quartets\"]::year").unwrap();
    assert_eq!(out, "", "{err}");
    let (out, err) = qua("/albums/*[::year = \"abc\"]::title").unwrap();
    assert_eq!(out, "", "{err}");
    assert!(!err.contains("error"), "{err}");
    assert!(err.contains("info TYPE_NOT_PUSHED (prefilter)"), "{err}");
}
