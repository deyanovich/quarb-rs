//! A plan over a column that a step reads as JSON by its own word
//! tells what the scan tells (the review of 2026-12-17, bridges-sql
//! W-9).
//!
//! `/raw<json>/k` asserts a notation on a text column, and the scan
//! tells of each text that is not written in it (NOT_IN_NOTATION).
//! A prefilter sent `json_valid(raw) AND …` ahead, the engine read
//! the rows that came back, and the rows that would have been told
//! of never arrived: the answer was the scan's and the warning was
//! not. The source is asked first whether a row the plan would read
//! holds such a text, and the conditions on JSON stay with the
//! engine where one does.
//!
//! Every value held here is what the tool printed when the work was
//! built, read against the scan's own answer before it was kept.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-json-plan-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("jc.db")).unwrap();
    db.execute_batch(
        r#"CREATE TABLE orders (id INTEGER PRIMARY KEY, raw TEXT, any);
           INSERT INTO orders VALUES
             (1, '{"k": 1}', '{"k": 1}'), (2, 'plain', 'plain'), (3, '{"k": 2}', '{"k": 2}'),
             (4, '', ''), (5, NULL, NULL), (6, '{"k":', 7), (7, '[1, 2]', 2.5),
             (8, '5', x'7b7d');
           CREATE TABLE clean (id INTEGER PRIMARY KEY, raw TEXT);
           INSERT INTO clean VALUES (1, '{"k": 1}'), (2, '{"k": 2}'), (3, NULL);"#,
    )
    .unwrap();
    dir
}

/// Standard output without its last line end, standard error
/// trimmed, and whether the run succeeded.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .env("HOME", dir)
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

/// The run by the plan and the run by the scan, which answer and
/// tell alike.
fn alike(dir: &Path, query: &str) -> (String, String) {
    let planned = qua(dir, &[query, "jc.db"]);
    let scanned = qua(dir, &["--no-pushdown", query, "jc.db"]);
    assert_eq!(planned, scanned, "{query}");
    assert!(planned.2, "{query}: {}", planned.1);
    (planned.0, planned.1)
}

#[test]
fn a_text_that_is_no_json_is_told_by_the_plan_as_by_the_scan() {
    let d = fixture("a-text-that-is-no-json-is-told");
    assert_eq!(
        alike(&d, "/orders/*[/raw<json>/k:: = 2]::id"),
        ("3".to_string(), WANT_THREE_TEXTS.to_string())
    );
    // a number and a blob are no texts, and a NULL has no node
    assert_eq!(
        alike(&d, "/orders/*[/any<json>/k:: = 2]::id"),
        ("3".to_string(), WANT_TWO_TEXTS.to_string())
    );
    // the texts told of are those of the rows the plan would read
    assert_eq!(
        alike(&d, "/orders/*[::id > 2][/raw<json>/k:: = 2]::id"),
        ("3".to_string(), WANT_NARROWED.to_string())
    );
    // where every text is JSON nothing is to tell, and the condition
    // goes ahead as it did
    assert_eq!(
        alike(&d, "/clean/*[/raw<json>/k:: = 2]::id"),
        ("2".to_string(), String::new())
    );
    let (_, said, _) = qua(&d, &["--info", "/clean/*[/raw<json>/k:: = 2]::id", "jc.db"]);
    assert!(
        said.contains(
            "info PUSHED (prefilter): partial pushdown: WHERE (json_valid(clean.raw) AND"
        ),
        "{said}"
    );
    // and where one is not, the plan says why it stood back
    let (_, said, _) = qua(
        &d,
        &["--info", "/orders/*[/raw<json>/k:: = 2]::id", "jc.db"],
    );
    assert!(said.contains(WANT_STOOD_BACK), "{said}");
    let _ = std::fs::remove_dir_all(&d);
}

const WANT_THREE_TEXTS: &str = r#"warning NOT_IN_NOTATION (/raw<json>): '<json>' reads a text as json: 3 texts are not written in it (the first: "plain"), and the step matches nothing there. Spell it another way: qua man NOT_IN_NOTATION"#;
const WANT_TWO_TEXTS: &str = r#"warning NOT_IN_NOTATION (/any<json>): '<json>' reads a text as json: 2 texts are not written in it (the first: "plain"), and the step matches nothing there. Spell it another way: qua man NOT_IN_NOTATION"#;
const WANT_NARROWED: &str = r#"warning NOT_IN_NOTATION (/raw<json>): '<json>' reads a text as json: 2 texts are not written in it (the first: ""), and the step matches nothing there. Spell it another way: qua man NOT_IN_NOTATION"#;
const WANT_STOOD_BACK: &str = "info CONDITION_NOT_PUSHED (prefilter): a row the plan would read holds a text under /raw<json> that is not written in json, and such a text is the run's to tell: the conditions on JSON stay with the engine; scanning";
