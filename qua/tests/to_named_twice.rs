//! `map`'s `--to` "restricts the mapping to a part of the structure",
//! and a part named twice is that part: one column written, the header
//! rule kept ("a name written twice in a header is refused ...
//! wherever a header is made"). Until 0.80 a NEW column named twice
//! was written twice, a header naming `x` two times, where an existing
//! column named twice was mapped once. The review of 2026-12-17,
//! commands-stdlib B9, lang's reading of 2026-12-18.
//!
//! Every value held here is what the tool printed when the work was
//! built.

/// Standard output folded to one line; after it, behind ` !! `, what
/// standard error says, folded the same.
fn qua(query: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .arg(query)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let fold = |b: &[u8]| {
        String::from_utf8_lossy(b)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let (o, e) = (fold(&out.stdout), fold(&out.stderr));
    if e.is_empty() {
        o
    } else {
        format!("{o} !! {e}")
    }
}

/// Every query answers what is written beside it; the ones that do
/// not are printed together.
fn held(pairs: &[(&str, &str)]) {
    let mut wrong = Vec::new();
    for (query, want) in pairs {
        let got = qua(query);
        if got != *want {
            wrong.push(format!("{query}\n    got:  {got}\n    want: {want}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// A new column, an existing one, a record's field, and two
/// names of which one is written twice.
#[test]
fn a_column_named_twice_is_written_once() {
    held(&[
        (
            r#"= #(@(a); %(1); %(2)) | map((:a + 1); --to=(:x; :x))"#,
            "#(@(a; x); %(1; 2); %(2; 3))",
        ),
        (
            r#"= #(@(a); %(1); %(2)) | map((:a + 1); --to=(:x; :x)) | json"#,
            "[{\"a\": 1, \"x\": 2}, {\"a\": 2, \"x\": 3}]",
        ),
        (
            r#"= #(@(a); %(1); %(2)) | map((:a + 1); --to=(:a; :a))"#,
            "#(@(a); %(2); %(3))",
        ),
        (
            r#"= #(@(a); %(1); %(2)) | map((:a + 1); --to=(:x; :y; :x))"#,
            "#(@(a; x; y); %(1; 2; 2); %(2; 3; 3))",
        ),
        (
            r#"= #(@(a); %(1); %(2)) | map((:a + 1); --to=(:x; :y))"#,
            "#(@(a; x; y); %(1; 2; 2); %(2; 3; 3))",
        ),
        (
            r#"= %(a = 1) | map((:a + 1); --to=(:x; :x))"#,
            "%(a = 1; x = 2)",
        ),
        (
            r#"= #(@(a); %(1); %(2)) | map((:a + 1); --to=:x)"#,
            "#(@(a; x); %(1; 2); %(2; 3))",
        ),
    ]);
}
