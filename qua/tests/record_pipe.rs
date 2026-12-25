//! A field runs to its `;` or to the closing parenthesis, pipes
//! included (the user's ruling of 2026-12-03, relayed by lang): in a
//! record's field, a call's operand and a list's item a pipe needs
//! no parentheses of its own, and the field is the body it would be
//! inside them. Until 0.76.0 a pipe after a field's VALUE was
//! refused with its cure, "a pipe after a field's value stands in
//! the field's own parentheses", and one after an operand with
//! "expected ')' to close the command's operands".

use std::path::PathBuf;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-recpipe-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("h.json"),
        r#"{"line":"Nay, answer me. Stand and unfold yourself."}"#,
    )
    .unwrap();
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

fn qua(tag: &str, query: &str) -> (String, String, bool) {
    let dir = fixture(tag);
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(&dir)
        .args(command_line(&[query, "h.json"]))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

#[test]
fn a_field_runs_to_its_semicolon_pipes_included() {
    let ok = |tag: &str, query: &str| -> String {
        let (out, err, ran) = qua(tag, query);
        assert!(ran, "{query}: {err}");
        assert_eq!(err, "", "{query}");
        out
    };
    // a record's field: the plain pipe and the aggregation pipe, in
    // the first field as in a later one
    assert_eq!(
        ok(
            "record",
            r#"^ | %(a = 1; says = (::line | words)[..3] | join(" "))"#
        ),
        r#"%(a = 1; says = "Nay, answer me.")"#
    );
    assert_eq!(
        ok("agg", r#"^ | %(a = 1; n = (::line | words) @| count)"#),
        "%(a = 1; n = 7)"
    );
    assert_eq!(
        ok(
            "first",
            r#"^ | %(says = ::line | upper | substr(1..3); a = 1)"#
        ),
        r#"%(says = "NAY"; a = 1)"#
    );
    // the field's own parentheses read as they did, and are the same
    // tree
    assert_eq!(
        ok(
            "parens",
            r#"^ | %(a = 1; says = ((::line | words)[..3] | join(" ")))"#
        ),
        r#"%(a = 1; says = "Nay, answer me.")"#
    );
    // a call's operand (the padded text is counted: the helper trims)
    assert_eq!(ok("call", r#"= pad("ab" | upper; 5) | cc"#), "5");
    assert_eq!(ok("call", r#"= pad("ab" | upper; 5) | trim"#), "AB");
    assert_eq!(ok("call2", r#"= lpad("7"; 3 | + 1) | cc"#), "4");
    // a list's item
    assert_eq!(
        ok("list", r#"^ | @(::line | lower | substr(1..3); "c")"#),
        r#"@("nay"; "c")"#
    );
    // a field that is a command by its bare word keeps its tail, as
    // it did
    assert_eq!(
        ok("word", r#"= @(3; 1; 2) | %(n = count; top = sort | last)"#),
        "%(n = 3; top = 3)"
    );
}

/// What stays as it was: a field that holds a pipe is a body, so a
/// bare word at its head names a command; the shorthand field has no
/// name to take; a predicate and an option's value keep their
/// parentheses; a record that is not closed says so.
#[test]
fn what_a_bare_pipe_does_not_change() {
    let refused = |tag: &str, query: &str| -> String {
        let (out, err, ran) = qua(tag, query);
        assert!(!ran, "{query} ran: {out}");
        err
    };
    assert!(
        refused("word", "= pad(ab | upper; 5)")
            .contains("'ab' is not a command; a bare word in a body names one"),
    );
    // without the pipe the bare word is the text it was
    let (out, _, ran) = qua("text", "= pad(ab; 5)");
    assert!(ran);
    assert_eq!(out, "ab");
    assert!(
        refused("shorthand", r#"^ | %(::line | upper)"#)
            .contains("a record field needs a name: give a computed value a key")
    );
    assert!(
        refused("predicate", r#"/*[:: | cc > 5]"#).contains("expected ']' to close a predicate")
    );
    assert!(
        refused("option", "= @(1; 2) @| sum(--of=$_ | neg)")
            .contains("in the option segment of 'sum' every token is an option")
    );
    let (_, err, ran) = qua("open", "= %(a = 1; b = 2");
    assert!(!ran);
    assert!(err.contains("')' to close the record"), "{err}");
}
