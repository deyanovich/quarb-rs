//! A call that an operator follows heads an expression in an
//! aggregate body, as it does in a plain push's: `.s@(sum(--of=::n)
//! - 1)`. The body ended at the call ("expected ')' to close the
//! aggregate push's body") in both spellings of the aggregate push.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-aggbody-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // Hamlet, act 1, scene 1: the first six speeches
    std::fs::write(
        dir.join("h.json"),
        r#"{"title":"Hamlet","speeches":[
            {"who":"BARNARDO","words":2,"line":"Who's there?"},
            {"who":"FRANCISCO","words":7,"line":"Nay, answer me. Stand and unfold yourself."},
            {"who":"BARNARDO","words":4,"line":"Long live the King!"},
            {"who":"FRANCISCO","words":1,"line":"Barnardo?"},
            {"who":"BARNARDO","words":1,"line":"He."},
            {"who":"FRANCISCO","words":7,"line":"You come most carefully upon your hour."}]}"#,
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

fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(command_line(&[args, &["h.json"]].concat()))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

/// The answers on one line, a space between two.
fn ok(dir: &Path, query: &str) -> String {
    let (out, err, ran) = qua(dir, &[query]);
    assert!(ran, "{query}: {err}");
    assert_eq!(err, "", "{query}");
    out.replace('\n', " ")
}

/// A call that an operator follows heads an expression, in every
/// aggregate body as in a plain push's: the call is read as the
/// body reads it, over the context, its operands its own. (The body
/// ended at the call: "expected ')' to close the aggregate push's
/// body".)
#[test]
fn a_call_in_a_body_heads_an_expression() {
    let d = fixture("call");
    let three = "= @(1; 2; 3) | ...";
    assert_eq!(
        ok(&d, &format!("{three} | .s@(sum(--of=$_ * 2) - 1) | $.s")),
        "11 11 11"
    );
    assert_eq!(
        ok(&d, &format!("{three} @| .s(sum(--of=$_ * 2) - 1) | $.s")),
        "11"
    );
    // the call keeps its own operand: the separator, not the input
    assert_eq!(
        ok(&d, &format!("{three} | .s@(join(\", \") ++ \"!\") | $.s")),
        "1, 2, 3! 1, 2, 3! 1, 2, 3!"
    );
    assert_eq!(
        ok(
            &d,
            &format!("{three} | .s@(sum(--of=$_ * 2) > 5 ? \"big\" : \"small\") | $.s")
        ),
        "big big big"
    );
    // a pipe after the call is the call's tail, as it was
    assert_eq!(
        ok(
            &d,
            &format!("{three} | .s@(sum(--of=$_ * 2) | $_ - 1) | $.s")
        ),
        "11 11 11"
    );
    // printed with the call in its own parentheses, which reads back
    let (out, _, _) = qua(
        &d,
        &["--expand", "= @(1; 2) | ... | .s@(sum(--of=$_ * 2) - 1)"],
    );
    assert_eq!(out, "= @(1; 2) | ... | .s@((sum(--of=$_ * 2)) - 1)");
    assert_eq!(ok(&d, &format!("{out} | $.s")), "5 5");
}
