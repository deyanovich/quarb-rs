//! `$$__` with no subcontext around it is told (spec: the invoking
//! position; the user's ruling of 2026-11-28, relayed by lang, of
//! the fifth silent answer of his sitting: "Agreed, proceed as
//! recommended"). The read is the thread a subcontext was entered
//! from; at the top level there is none and it is null. A condition
//! written on a step that reads it therefore tests against nothing,
//! and its negation holds for every row. The answer stays what it
//! was, and the read is told once, as written.

use std::path::PathBuf;

/// Chapters of a book and of its translation, which lacks the second.
fn mounts(tag: &str) -> (PathBuf, [String; 2]) {
    let dir = std::env::temp_dir().join(format!("quarb-no-invoker-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("en.json"),
        r#"[{"ch": 1, "t": "One"}, {"ch": 2, "t": "Two"}, {"ch": 3, "t": "Three"}]"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("fr.json"),
        r#"[{"ch": 1, "t": "Un"}, {"ch": 3, "t": "Trois"}]"#,
    )
    .unwrap();
    let named = [
        format!("en={}", dir.join("en.json").to_str().unwrap()),
        format!("fr={}", dir.join("fr.json").to_str().unwrap()),
    ];
    (dir, named)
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

/// The answer's lines and what was told beside it.
fn told(query: &str, mounts: &[String; 2]) -> (Vec<String>, Vec<String>) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(command_line(&[
            query,
            mounts[0].as_str(),
            mounts[1].as_str(),
        ]))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{query}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let lines = |bytes: &[u8]| -> Vec<String> {
        String::from_utf8_lossy(bytes)
            .lines()
            .map(str::to_string)
            .collect()
    };
    (lines(&out.stdout), lines(&out.stderr))
}

const LINE: &str = "warning NO_INVOKER ($$__::ch): '$$__::ch' reads the thread a subcontext was \
                    entered from, and no subcontext encloses it here: it is null. A condition \
                    written on a step reads its thread after the pipe, '@| [cond]'. Spell it \
                    another way: qua man NO_INVOKER";

#[test]
fn the_read_on_a_step_of_the_top_level_is_told() {
    let (_dir, m) = mounts("step");
    // the chapters the translation lacks, asked on the step: the
    // inner test matches nothing, the negation holds for every row
    let (rows, lines) = told("/en/*[!^/fr/*[::ch = $$__::ch]]::ch", &m);
    assert_eq!(rows, ["1", "2", "3"]);
    assert_eq!(lines, [LINE]);
    // un-negated, no row
    let (rows, lines) = told("/en/*[^/fr/*[::ch = $$__::ch]]::ch", &m);
    assert_eq!(rows, [""; 0]);
    assert_eq!(lines, [LINE]);
    // the rounded spelling is the same read, told under the canonical
    let (rows, lines) = told("/en/*[::ch = ((__))::ch]::ch", &m);
    assert_eq!(rows, [""; 0]);
    assert_eq!(lines, [LINE]);
    // in a value, and in a correlation's condition, whose driver is
    // `$$0` and no invoking thread
    let (rows, lines) = told("= $$__", &m);
    assert_eq!(rows, ["null"]);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with("warning NO_INVOKER ($$__): "),
        "{lines:?}"
    );
    let (rows, lines) = told("/en/* <=> /fr/*[::ch = $$__::ch] | ::ch", &m);
    assert_eq!(rows, [""; 0]);
    assert_eq!(
        lines,
        [LINE.replace(
            "A condition written on a step reads its thread after the pipe, '@| [cond]'",
            "In a correlation's condition the driving thread is '$$0'"
        )]
    );
    // which answers
    let (rows, lines) = told("/en/* <=> /fr/*[::ch = $$0::ch] | ::ch", &m);
    assert_eq!(rows, ["1", "3"]);
    assert_eq!(lines, [""; 0]);
}

#[test]
fn inside_a_subcontext_the_read_has_its_thread_and_is_quiet() {
    let (_dir, m) = mounts("inside");
    // the same condition after the pipe: the thread is the position
    // it reads, and the answer is the one that was meant
    let (rows, lines) = told("/en/* @| [!^/fr/*[::ch = $$__::ch]] | ::ch", &m);
    assert_eq!(rows, ["2"]);
    assert_eq!(lines, [""; 0]);
    // in an operand
    let (rows, lines) = told("/en/* | %(::ch; fr = (^/fr/*[::ch = $$__::ch]::t))", &m);
    assert_eq!(
        rows,
        [
            "%(ch = 1; fr = \"Un\")",
            "%(ch = 2; fr = null)",
            "%(ch = 3; fr = \"Trois\")",
        ]
    );
    assert_eq!(lines, [""; 0]);
}

#[test]
fn the_page_behind_the_door() {
    let page = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(["man", "NO_INVOKER"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(page.status.success());
    let page = String::from_utf8_lossy(&page.stdout).to_string();
    assert!(page.starts_with("NO_INVOKER — warning, spec"), "{page}");
    assert!(page.contains("`@| [cond]`"), "{page}");
}
