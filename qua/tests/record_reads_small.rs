//! Two reads of records that answered otherwise than their twins (the
//! review of 2026-12-17, evaluation W1 and W2).
//!
//! A field glued to a regula reads what the field read after a pipe
//! reads (spec: Field reads by topic, "on a list it reads the field of
//! each item as a list"): until 0.80 `$.l:n` on a regula holding a
//! list of records was null with no word.
//!
//! The record array "constructs the list of records as the table
//! literal constructs a table, rows positional by the header or named
//! and laid under it by name": until 0.80 a positional item after a
//! named one was written over the named field.
//!
//! Every value held here is what the tool printed when the work was
//! built.

/// Standard output folded to one line; after it, behind ` !! `, what
/// standard error says.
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

#[test]
fn a_field_glued_to_a_regula_reads_as_after_a_pipe() {
    held(&[
        ("= @(%(n = 1); %(n = 2)) | .l | $.l:n", "@(1; 2)"),
        ("= @(%(n = 1); %(n = 2)) | .l | $.l | :n", "@(1; 2)"),
        ("= @(%(n = 1); %(m = 2)) | .l | $.l:n", "@(1; null)"),
        (
            "= @(1; 2; 3) | .l | $.l:name",
            "@(null; null; null) !! warning NOT_A_RECORD (:name): 3 values read for the field are no record (the first: a number 1) and answer null; a record still serialized as text is decoded before the read ('| decode(json) | :name'). Spell it another way: qua man NOT_A_RECORD",
        ),
        (
            "= @(1; 2; 3) | .l | $.l | :name",
            "@(null; null; null) !! warning NOT_A_RECORD (:name): 3 values read for the field are no record (the first: a number 1) and answer null; a record still serialized as text is decoded before the read ('| decode(json) | :name'). Spell it another way: qua man NOT_A_RECORD",
        ),
        // a record and a scalar, as before
        ("= %(n = 1) | .r | $.r:n", "1"),
        (
            "= 5 | .s | $.s:n",
            "null !! warning NOT_A_RECORD (:n): 1 value read for the field is no record (a number 5) and answers null; a record still serialized as text is decoded before the read ('| decode(json) | :n'). Spell it another way: qua man NOT_A_RECORD",
        ),
        ("= @(%(n = 1); %(n = 2)) | .l | $.l[1]:n", "1"),
    ]);
}

#[test]
fn a_positional_item_takes_the_next_free_name() {
    held(&[
        (
            r#"= @%(@(name; age); %(name = "X"; 30))"#,
            "@(%(name = \"X\"; age = 30))",
        ),
        (
            r#"= #(@(name; age); %(name = "X"; 30))"#,
            "#(@(name; age); %(\"X\"; 30))",
        ),
        (
            r#"= @%(@(name; age); %(age = 30; "X"))"#,
            "@(%(name = \"X\"; age = 30))",
        ),
        (
            r#"= #(@(name; age); %(age = 30; "X"))"#,
            "#(@(name; age); %(\"X\"; 30))",
        ),
        (
            r#"= @%(@(name; age); %("X"; 30); %("Y"; age = 31))"#,
            "@%(@(name; age); %(\"X\"; 30); %(\"Y\"; 31))",
        ),
        (
            r#"= @%(@(name; age); %(name = "X"; 30; 31))"#,
            " !! error REFUSED (query): refused: row 1 has more positional values than the header has names (2); name the rest",
        ),
        (
            r#"= #(@(name; age); %(name = "X"; 30; 31))"#,
            " !! error REFUSED (query): refused: row 1 has 3 values, the header 2 columns",
        ),
    ]);
}
