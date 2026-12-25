//! A message quotes what stands in the query. A `#` that opens no
//! table literal was quoted with the literal's parenthesis:
//! `/works/1::title#x` answered "unexpected trailing input at '#('",
//! text the query does not hold (lang's finding of 2026-12-18, met
//! while a provenance string was run as a query; fix F47).
//!
//! The value held here is what the tool printed when the work was
//! built.

#[test]
fn a_hash_that_opens_no_table_is_quoted_as_it_stands() {
    let dir = std::env::temp_dir().join(format!("quarb-trailing-hash-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("works.json"), r#"{"works":[{"title":"Iliad"}]}"#).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(&dir)
        .args(["/works/1::title#x", "works.json"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert_eq!(
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).trim_end().to_string(),
            String::from_utf8_lossy(&out.stderr).trim_end().to_string()
        ),
        (
            Some(1),
            String::new(),
            "error SYNTAX (query): parse error: unexpected trailing input at '#' (at character \
             16)"
            .to_string()
        )
    );
}
