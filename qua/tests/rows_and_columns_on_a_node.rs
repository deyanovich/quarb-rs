//! `rows` and `columns` are the names of `| @` and `| %` (spec: "rows
//! and columns name the two views"; the commands' table: "the name
//! of | @", "the name of | %"), on a node as on a value. On a node
//! the reading asked for the signs alone: `columns` was refused as
//! rows with no field names, and `rows` answered `@(null)` where
//! `| @` has its pointed refusal (the review of 2026-12-17,
//! commands-stdlib W3).

use std::path::{Path, PathBuf};

const NUMS: &str = r#"{"rows":[{"name":"Iliad","n":24},{"name":"Odyssey","n":24},{"name":"Aeneid","n":12}]}
"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-rowscols-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("nums.json"), NUMS).unwrap();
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

/// Standard output and standard error, each trimmed.
fn qua(dir: &Path, query: &str) -> (String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .args(command_line(&[query, "nums.json"]))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    )
}

#[test]
fn columns_on_a_node_is_the_record_of_its_properties() {
    let d = fixture("columns");
    let record = "%(name = \"Iliad\"; n = 24)".to_string();
    for query in [
        "/rows/1 | %",
        "/rows/1 | columns",
        // a node held as a value, read from another thread
        "/rows/1 | .n | ^/rows/2 | $.n | %",
        "/rows/1 | .n | ^/rows/2 | $.n | columns",
    ] {
        assert_eq!(qua(&d, query), (record.clone(), String::new()), "{query}");
    }
    // in a field the name is the one spelling
    assert_eq!(
        qua(&d, "/rows/1 | %(whole = columns)"),
        (WANT_FIELD.to_string(), String::new())
    );
    let _ = std::fs::remove_dir_all(&d);
}

const WANT_FIELD: &str = "%(whole = %(name = \"Iliad\"; n = 24))";

#[test]
fn rows_on_a_node_is_refused_as_the_sign_is() {
    let d = fixture("rows");
    for name in ["@", "rows"] {
        assert_eq!(
            qua(&d, &format!("/rows/1 | {name}")),
            (
                String::new(),
                format!(
                    "error REFUSED (query): refused: {name}: a node has no row reading; '| %' \
                     reads its properties as a record, '| #' a tabula node as a table"
                )
            ),
            "{name}"
        );
    }
    // on a value the two spellings agree, as they did
    assert_eq!(qua(&d, "= 5 | rows"), ("@(5)".to_string(), String::new()));
    assert_eq!(
        qua(&d, "= %(a = 1) | columns"),
        ("%(a = 1)".to_string(), String::new())
    );
    let _ = std::fs::remove_dir_all(&d);
}
