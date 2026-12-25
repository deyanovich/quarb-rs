//! UNBOUND_REGULA (the user's rulings of 2026-11-25): a recall of a
//! regula the thread does not hold when the read is made is the
//! run's error, in plain text and in an executed quarq alike. It
//! answered null in silence. A quarq's body is not checked where it
//! is written: a quarq written before a push may be applied after
//! it. A read whose absence the query answers for, on the left of
//! `??` or in an interpolation with a default, is not refused. A
//! name no push of the query files is told when the query is parsed,
//! under the same code.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-unbound-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.json"),
        r#"{"books":[{"title":"Anna Karenina","author":"Tolstoy","tags":["novel","court"]},
                    {"title":"Iliad","author":"Homer","tags":["war"]}]}"#,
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

fn qua(dir: &Path, query: &str) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(command_line(&[query, "t.json"]))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

fn ok(dir: &Path, query: &str) -> String {
    let (out, err, ran) = qua(dir, query);
    assert!(ran, "{query}: {err}");
    assert_eq!(err, "", "{query}");
    out
}

/// The error's line, less the door to the manual.
fn refused(dir: &Path, query: &str) -> String {
    let (out, err, ran) = qua(dir, query);
    assert!(!ran, "{query} ran: {out}");
    err.split(". Spell it another way")
        .next()
        .unwrap()
        .to_string()
}

#[test]
fn a_read_of_a_regula_the_thread_lacks_is_refused() {
    let d = fixture("read");
    // plain text: a name filed only after the read
    assert_eq!(
        refused(&d, "= 5 | $.k | .k(3)"),
        "error UNBOUND_REGULA ($.k): refused: the thread holds no regula '.k' where '$.k' is \
         read; it holds none"
    );
    // a quarq run where its name never was, by each of its recalls
    // and under `map`: the same read, the same refusal
    assert_eq!(
        refused(&d, "= 5 | .f(q($_ * $.k)) | 7 | &$.f"),
        "error UNBOUND_REGULA ($.k): refused: the thread holds no regula '.k' where '$.k' is \
         read; it holds .f"
    );
    for q in [
        // the closure's window ends at the quarq's push
        "= 5 | .f(q($_ * $.k)) | .k(3) | 7 | &$.f!",
        "= 5 | .f(q($_ * $.k)) | .k(3) | 7 | &$.f!!",
        "= @(7; 8) | map(q($_ * $.k))",
    ] {
        let e = refused(&d, q);
        assert!(
            e.starts_with(
                "error UNBOUND_REGULA ($.k): refused: the thread holds no regula '.k' where \
                 '$.k' is read"
            ),
            "{q}: {e}"
        );
    }
    // an ordinal past the regulae, where the parser cannot count
    assert_eq!(
        refused(&d, "= 5 | .f(q($_ * $.3)) | 7 | &$.f"),
        "error UNBOUND_REGULA ($.3): refused: the thread holds no regula at '$.3' where it \
         is read; it holds 1 value"
    );
}

#[test]
fn a_regula_that_is_there_is_read_as_ever() {
    let d = fixture("there");
    // the bare recall binds where it is applied: a name pushed
    // after the quarq and before its use
    assert_eq!(ok(&d, "= 5 | .f(q($_ * $.k)) | .k(3) | 7 | &$.f"), "21");
    // the body's own push
    assert_eq!(ok(&d, "= 5 | .f(q(.k(3) | $_ * $.k)) | 7 | &$.f"), "21");
    assert_eq!(ok(&d, "= 5 | .k(1) | $.k"), "1");
    // a regula that is there and null is there
    assert_eq!(ok(&d, "= 5 | .k(null) | $.k"), "null");
}

#[test]
fn a_read_the_query_answers_for_is_not_refused() {
    let d = fixture("default");
    assert_eq!(ok(&d, "= 5 | ($.k ?? 0) | .k(3)"), "0");
    assert_eq!(ok(&d, r#"= 5 | "${.k:-none}" | .k(3)"#), "none");
    assert_eq!(ok(&d, "= 5 | .f(q($_ * ($.k ?? 2))) | 7 | &$.f"), "14");
    // the accumulator's first round
    assert_eq!(ok(&d, "= 5 | .acc(($.acc ?? 0) + $_){3} | $.acc"), "15");
    // the default's own right side is a read like any other
    let e = refused(&d, "= 5 | ($.k ?? $.j) | .k(3) | .j(4)");
    assert!(
        e.starts_with("error UNBOUND_REGULA ($.j): refused: the thread holds no regula '.j'"),
        "{e}"
    );
}

/// After a reduction the one thread holds the regulae its threads
/// shared. A read of one they did not share gives the reason with
/// the refusal.
#[test]
fn the_one_thread_after_a_reduction_says_why() {
    let d = fixture("reduced");
    assert_eq!(
        refused(
            &d,
            "//books/* | .a(::author) | /tags/* @| count | %(tags = $_; author = $.a)"
        ),
        "error UNBOUND_REGULA ($.a): refused: the threads did not share '.a', so the one \
         thread after the reduction does not hold it where '$.a' is read"
    );
    assert_eq!(
        ok(
            &d,
            r#"//books/* | .a(::author) | /tags/* @| count | %(tags = $_; author = $.a ?? "several")"#
        ),
        r#"%(tags = 3; author = "several")"#
    );
    // a regula every thread holds with one value goes on
    assert_eq!(
        ok(
            &d,
            r#"//books/* | .s("shelf") | /tags/* @| count | %(tags = $_; at = $.s)"#
        ),
        r#"%(tags = 3; at = "shelf")"#
    ); // In a body fed its context as a whole no reduction has left a
    // thread yet: the body is the reader, an aggregate push's, a
    // pipeline inside it, a field of the aggregate record.
    for q in [
        "//books/* | .a(::author) | .n@($.a) | $.n",
        "//books/* | .a(::author) | .n@(@@_ | ... | $.a) | $.n",
        "//books/* | .a(::author) @| %(n = count; a = $.a)",
    ] {
        assert_eq!(
            refused(&d, q),
            "error UNBOUND_REGULA ($.a): refused: the threads did not share '.a', so the \
             body, read once for all of them, does not hold it where '$.a' is read; every \
             member's value is in the list '#.:a', and a reducer reads each member's by \
             '--of=$.a'",
            "{q}"
        );
    }
    // a reducer's `--of` reads each thread's own, and the default
    // answers for the body as for the thread
    assert_eq!(
        ok(
            &d,
            "//books/* | .a(::author) | .n@(count(--of=$.a)) | $.n @| first"
        ),
        "2"
    );
    assert_eq!(
        ok(
            &d,
            r#"//books/* | .a(::author) | .n@($.a ?? "several") | $.n @| first"#
        ),
        "several"
    );
}

/// A name no push of the query files is told when the query is
/// parsed, under the same code; the check is the whole query's and
/// has no point to be before.
#[test]
fn a_name_pushed_nowhere_is_told_at_the_parse() {
    let d = fixture("parse");
    assert_eq!(
        refused(&d, "= $.x"),
        "error UNBOUND_REGULA (query): parse error: no push '.x' in the query; nothing is \
         pushed (at character 4)"
    );
    assert_eq!(
        refused(&d, "= 5 | .v(1) | $.w"),
        "error UNBOUND_REGULA (query): parse error: no push '.w' in the query; the regulae \
         are .v (at character 16)"
    );
    assert_eq!(
        refused(&d, "= 5 | $.3"),
        "error UNBOUND_REGULA (query): parse error: no regula has the ordinal '.3'; the \
         query pushes 0 values (at character 8)"
    );
}
