//! What the commands that order or tell apart say of texts that write
//! numbers, and the type on a read that reads them (spec: the keyed
//! commands, Projection values; the user's rulings of 2026-11-29,
//! relayed by lang: "I'm fine with the warning", of a mixed column "I
//! would add a warning when sorting mixed items with a pointer to the
//! --as= option", and of the narrowing "agreed": a command that
//! ORDERS tells whenever it ordered such texts, a command that only
//! TELLS APART tells where the text reading changed its answer).
//!
//! A CSV cell is a text. `sort_by(::age)` over 10, 9, 100 answered
//! 9, 10, 100 by reading each as its number; it orders the texts now,
//! 10, 100, 9, and says so once, naming the two remedies.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-keyed-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("keyed.csv"),
        "name,age,year,code\nAda,10,2020,2\nBo,9,2020,2.0\nCy,100,2021,x\n",
    )
    .unwrap();
    dir
}

/// The answer on one line and what the run said beside it.
fn qua(dir: &Path, query: &str) -> (String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .current_dir(dir)
        .args([query, "keyed.csv"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{query}: {err}");
    (
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .replace('\n', " "),
        err,
    )
}

const REMEDIES: &str = "a text is a text to a command that orders or tells apart; read them as \
                        numbers with a type on the read, '::age<int>', or with '--as=number'; \
                        '--as=text' says that the texts are meant as they are written";

#[test]
fn a_command_that_orders_tells_whenever_it_ordered_such_texts() {
    let d = fixture("orders");
    for (query, answer, site) in [
        (
            "/row @| sort_by(::age) | ::name",
            "Ada Cy Bo",
            "sort_by(::age)",
        ),
        ("/row @| top(1; ::age) | ::name", "Bo", "top(1; ::age)"),
        ("/row @| max_by(::age) | ::name", "Bo", "max_by(::age)"),
        ("/row::age @| sort", "10 100 9", "sort"),
    ] {
        let (out, err) = qua(&d, query);
        assert_eq!(out, answer, "{query}");
        assert_eq!(
            err,
            format!(
                "warning NUMBERS_AS_TEXT ({site}): 3 texts that write numbers were ordered as \
                 texts (the first: \"10\" and \"9\"): {REMEDIES}. Spell it another way: qua man \
                 NUMBERS_AS_TEXT"
            ),
            "{query}"
        );
    }
    // read as numbers, by the type on the read or by the command's
    // option, the order is the numbers' and nothing is said
    for query in [
        "/row @| sort_by(::age<int>) | ::name",
        "/row @| sort_by(::age; --as=number) | ::name",
    ] {
        assert_eq!(
            qua(&d, query),
            ("Bo Ada Cy".to_string(), String::new()),
            "{query}"
        );
    }
    assert_eq!(
        qua(&d, "/row @| max_by(::age<int>) | ::name"),
        ("Cy".to_string(), String::new())
    );
    // words are words
    assert_eq!(
        qua(&d, "/row::name @| sort"),
        ("Ada Bo Cy".to_string(), String::new())
    );
}

#[test]
fn a_command_that_tells_apart_tells_where_the_answer_changed() {
    let d = fixture("tells");
    // years are told apart as numbers would tell them: nothing said
    assert_eq!(
        qua(&d, "/row::year @| unique"),
        ("2020 2021".to_string(), String::new())
    );
    assert_eq!(
        qua(&d, "/row @|{.::year} %($.year; n = count)"),
        (
            r#"%(year = "2020"; n = 2) %(year = "2021"; n = 1)"#.to_string(),
            String::new()
        )
    );
    // "2" and "2.0" write one number and are two texts: told
    for (query, answer, site) in [
        ("/row::code @| unique", "2 2.0 x", "unique"),
        (
            "/row @|{.::code} %($.code; n = count)",
            r#"%(code = "2"; n = 1) %(code = "2.0"; n = 1) %(code = "x"; n = 1)"#,
            "@|{.code}",
        ),
    ] {
        let (out, err) = qua(&d, query);
        assert_eq!(out, answer, "{query}");
        assert_eq!(
            err,
            format!(
                "warning NUMBERS_AS_TEXT ({site}): 1 value was told apart from another writing \
                 of its number (\"2\" and \"2.0\"): {REMEDIES}. Spell it another way: qua man \
                 NUMBERS_AS_TEXT"
            ),
            "{query}"
        );
    }
    assert_eq!(
        qua(&d, "/row::code @| unique(--as=number)"),
        ("2 x".to_string(), String::new())
    );
}

/// A type on a read: the value under the type, null where it does
/// not read, told once for the spelling (NOT_OF_TYPE).
#[test]
fn a_type_on_a_read_answers_null_and_says_what_did_not_read() {
    let d = fixture("typed");
    let (out, err) = qua(&d, "/row | ::code<float>");
    assert_eq!(out, "2.0 2.0 null");
    assert_eq!(
        err,
        "warning NOT_OF_TYPE (::code<float>): '<float>' reads a value as float: 1 value does not \
         read as float (\"x\") and answers null. Spell it another way: qua man NOT_OF_TYPE"
    );
    let (out, err) = qua(&d, "/row | ::name<int>");
    assert_eq!(out, "null null null");
    assert!(
        err.contains("3 values do not read as int (the first: \"Ada\") and answer null"),
        "{err}"
    );
    // in a predicate and as a key
    let (out, _) = qua(&d, "/row[::code<int> = 2]::name");
    assert_eq!(out, "Ada Bo");
    let (out, _) = qua(&d, "/row[::age<int> > 9]::name");
    assert_eq!(out, "Ada Cy");
}
