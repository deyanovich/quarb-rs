//! The aggregation pipe at the head of a quarq's body (spec: Quarqs;
//! the user's ruling of 2026-11-28, relayed by lang: "Agreed", to
//! mend the head). Where every thread holds the one quarq, an
//! aggregation inside it reads the whole context: `q($_ @| count)`
//! spliced over three titles answers 3. Written short, `q(@| count)`
//! was read as the view `@` and then a plain pipe, and answered 1 on
//! each thread. It is the aggregation pipe now, as `@` before a pipe
//! is after any command; the view at the head stands after the
//! body's own pipe, `q(| @ | count)`, and prints so.

use std::path::PathBuf;

fn shelf(tag: &str) -> (PathBuf, String) {
    let dir = std::env::temp_dir().join(format!("quarb-quarq-head-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("shelf.json");
    std::fs::write(
        &file,
        r#"{"books": [{"title": "Anna Karenina"}, {"title": "Resurrection"}, {"title": "Ivanhoe"}]}"#,
    )
    .unwrap();
    let path = file.to_str().unwrap().to_string();
    (dir, path)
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

fn qua(args: &[&str]) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(command_line(args))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stderr), "", "{args:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn the_aggregation_pipe_heads_a_quarqs_body() {
    let (_dir, f) = shelf("head");
    let spliced = |body: &str| qua(&[&format!("^ | {body} | .f | ^/books/*::title | &$.f"), &f]);
    // the short form is the long one
    assert_eq!(spliced("q($_ @| count)"), "3");
    assert_eq!(spliced("q(@| count)"), "3");
    // the space is not read there, as it is not after a command
    assert_eq!(spliced("q(@ | count)"), "3");
    // more than one, and a selection of threads
    assert_eq!(spliced("q(@| sort @| first)"), "Anna Karenina");
    assert_eq!(spliced("q(@| [1])"), "Anna Karenina");
    // a fold at the head, as it was: one group a title
    assert_eq!(spliced("q(@|{.::title} count)"), "1\n1\n1");
    // the view at the head, after the body's own pipe: each thread's
    assert_eq!(spliced("q(| @ | count)"), "1\n1\n1");
}

#[test]
fn a_body_prints_the_head_it_was_written_with() {
    let (_dir, f) = shelf("print");
    for (written, printed) in [
        ("q(@| count)", "q(@| count)"),
        ("q(@ | count)", "q(@| count)"),
        ("q(| @ | count)", "q(| @ | count)"),
        ("q(@)", "q(@)"),
        ("q(| @)", "q(@)"),
        ("q($_ @| count)", "q($_ @| count)"),
    ] {
        // as a value, and as the canonical text
        assert_eq!(
            qua(&[&format!("= {written} | .f | $.f"), &f]),
            printed,
            "{written}"
        );
        assert_eq!(
            qua(&["--expand", &format!("= {written}"), &f]),
            format!("= {printed}"),
            "{written}"
        );
    }
}
