//! NOT_A_LIST (the user's rulings of 2026-11-26): after the plain
//! pipe a command whose input is a list, a reducer or a selection by
//! key, reads each thread's topic, and a topic that is no list,
//! record or table is read as a list of one. `= 5 | count` is 1,
//! `/books/* | sort` sorts nothing, `::pages | sum` is each number
//! again. The answers stay ("@(1;2) | count should give 2 … should
//! only apply to plain pipes with a non-iterable topic"); the run
//! warns once for the command. The call form whose first operand is
//! a lone literal is the same slip, `(join("+"))` being `("+" |
//! join)`: its warning, and the refusal where the command is refused
//! for what it was left with, name the spelling with the input
//! first. (At the head of a field of a record that stands right
//! after a pipe the call reads the pipe's value from 0.79, so the
//! call form is written in a parenthesis here.)

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-notalist-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("b.json"),
        r#"{"books":[{"title":"Anna Karenina","pages":500,"tags":["a","c"]},
                    {"title":"Iliad","pages":200,"tags":["c"]},
                    {"title":"Odyssey","pages":300,"tags":["a"]}]}"#,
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
        .args(command_line(&[query, "b.json"]))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .replace('\n', " "),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

/// The answer and the one warning, less the door to the manual.
fn warned(dir: &Path, query: &str) -> (String, String) {
    let (out, err, ran) = qua(dir, query);
    assert!(ran, "{query}: {err}");
    assert_eq!(err.lines().count(), 1, "{query}: {err}");
    (
        out,
        err.trim_end_matches(". Spell it another way: qua man NOT_A_LIST")
            .to_string(),
    )
}

fn quiet(dir: &Path, query: &str) -> String {
    let (out, err, ran) = qua(dir, query);
    assert!(ran, "{query}: {err}");
    assert_eq!(err, "", "{query}");
    out
}

#[test]
fn a_lone_value_under_a_list_command_is_told() {
    let d = fixture("lone");
    assert_eq!(
        warned(&d, "= 5 | count"),
        (
            "1".to_string(),
            "warning NOT_A_LIST (pipeline): 'count' takes a list: after the plain pipe it was handed \
             a lone value (5) and read it as a list of one; the threads together are read \
             after the aggregation pipe, '@| count', and a list is handed to it as the topic, \
             '::tags | count'"
                .to_string()
        )
    );
    // counted over the threads, the first shown: a value, a node
    let (out, told) = warned(&d, "/books/* | ::pages | sum");
    assert_eq!(out, "500 200 300");
    assert!(
        told.contains(
            "'sum' takes a list: after the plain pipe it was handed a lone value 3 times (the first: 500)"
        ),
        "{told}"
    );
    let (out, told) = warned(&d, "/books/* | sort");
    assert_eq!(out, "null null null");
    assert!(
        told.contains(
            "'sort' takes a list: after the plain pipe it was handed a lone value 3 times (the first: /books/1)"
        ),
        "{told}"
    );
    // a text and a boolean are no lists
    for (q, first) in [
        (r#"= "abc" | count"#, r#""abc""#),
        ("= true | count", "true"),
        ("= 5 | first", "5"),
    ] {
        let (_, told) = warned(&d, q);
        assert!(
            told.contains(&format!("was handed a lone value ({first})")),
            "{q}: {told}"
        );
    }
}

#[test]
fn what_a_list_command_reads_is_not_told() {
    let d = fixture("quiet");
    // a list, a record, a table
    assert_eq!(quiet(&d, "= @(1; 2) | count"), "2");
    assert_eq!(quiet(&d, "= %(a = 1; b = 2) | count"), "2");
    assert_eq!(quiet(&d, "= @(%(a = 1); %(a = 2)) | # | count"), "2");
    assert_eq!(quiet(&d, "/books/* | ::tags | count"), "2 1 1");
    assert_eq!(
        quiet(&d, r#"/books/* | ::tags | sort | join("+")"#),
        "a+c c a"
    );
    // the aggregation pipe reads the threads
    assert_eq!(quiet(&d, "/books/* | ::pages @| sum"), "1000");
    // the map pipe's items are its own rule
    assert_eq!(quiet(&d, "/books/* | ::tags $| count"), "@(1; 1) @(1) @(1)");
    // a command that reads a lone value as well as a structure
    assert_eq!(quiet(&d, "= 5 | type"), "int");
    // a null topic is no lone value: every list command answers null
    // for it, and nothing is told
    assert_eq!(quiet(&d, "= null | count"), "null");
    assert_eq!(quiet(&d, "= null | first"), "null");
    assert_eq!(quiet(&d, "= null | sort"), "null");
    // a reducer of values on a node with nothing projected is told
    // as that, once
    let (out, err, ran) = qua(&d, "/books/* | sum");
    assert!(ran);
    assert_eq!(out, "null null null");
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.starts_with("warning NOT_A_VALUE"), "{err}");
}

/// The call form over a path that navigates takes what the path
/// reached: a list of one where it reached one node, by the reader's
/// own writing, and nothing to tell. (Lang's finding of 2026-11-28:
/// `n = count(/chapters/*)` on a book of one chapter answered 1,
/// rightly, and was told "one lone value (true)".) A lone property
/// in that place is still the slip the warning is for.
#[test]
fn a_path_that_reaches_one_node_is_no_lone_value() {
    let d = fixture("path");
    // two tags, one and one: each count right, and no word
    assert_eq!(
        quiet(&d, "/books/* | %(::title; n = count(/tags/*))"),
        "%(title = \"Anna Karenina\"; n = 2) %(title = \"Iliad\"; n = 1) %(title = \"Odyssey\"; n = 1)"
    );
    // projected, under another reducer, and in a predicate
    assert_eq!(
        quiet(&d, "/books/* | %(::title; t = join(/tags/*::; \"+\"))"),
        "%(title = \"Anna Karenina\"; t = \"a+c\") %(title = \"Iliad\"; t = \"c\") %(title = \"Odyssey\"; t = \"a\")"
    );
    assert_eq!(
        quiet(&d, "/books/*[count(/tags/*) > 1]::title"),
        "Anna Karenina"
    );
    assert_eq!(quiet(&d, "/books/* | .n(count(/tags/*)) | $.n"), "2 1 1");
    // a property of the thread's own node, one value: told as ever
    let (out, err) = warned(&d, "/books/* | %(n = count(::title))");
    assert_eq!(out, "%(n = 1) %(n = 1) %(n = 1)");
    assert!(
        err.contains(
            "'count' takes a list: after the plain pipe it was handed a lone value 3 times"
        ),
        "{err}"
    );
}

/// A lone value read from a regula: a push of one result holds the
/// value itself and of several a list, so a list command over the
/// recall is told or not by the data's count. The warning is right
/// and stays; its remedy names what cures it, the list view at the
/// push, where it named the aggregation pipe and the topic (lang's
/// finding of 2026-11-28).
#[test]
fn a_lone_value_read_from_a_regula_is_pointed_at_its_push() {
    let d = fixture("regula");
    // two tags, one and one
    let (out, err) = warned(
        &d,
        "/books/* | .c(/tags/*::) | %(::title; last = ($.c | last))",
    );
    assert_eq!(
        out,
        "%(title = \"Anna Karenina\"; last = \"c\") %(title = \"Iliad\"; last = \"c\") %(title = \"Odyssey\"; last = \"a\")"
    );
    assert_eq!(
        err,
        "warning NOT_A_LIST (pipeline): 'last' takes a list: read from '$.c' it was handed a \
         lone value 2 times (the first: \"c\") and read each as a list of one; a push of one \
         result holds the value itself, and the list view where it is pushed makes it a list \
         whatever the count, '.c(… @| @)'"
    );
    // the call form over the recall the same
    let (_, err) = warned(&d, "/books/* | .c(/tags/*::) | %(n = count($.c))");
    assert!(
        err.contains("'count' takes a list: read from '$.c' it was handed a lone value 2 times"),
        "{err}"
    );
    // the spelling the line names is quiet
    assert_eq!(
        quiet(
            &d,
            "/books/* | .c(/tags/*:: @| @) | %(::title; last = ($.c | last))"
        ),
        "%(title = \"Anna Karenina\"; last = \"c\") %(title = \"Iliad\"; last = \"c\") %(title = \"Odyssey\"; last = \"a\")"
    );
}

#[test]
fn the_call_form_names_the_spelling_with_the_input_first() {
    let d = fixture("call");
    // A parenthesis that is a field of the record after the pipe is
    // read as the aggregate push reads its body (the user's ruling of
    // 2026-12-23, L128): `(join("+"))` there is the command over what
    // the pipe passes, as `.all@(join("+"))` is. Until 0.80 it was
    // `("+" | join)`, the answer "+" with this warning.
    assert_eq!(
        quiet(
            &d,
            r#"/books/* | ::title @| %(n = count; names = (join("+")))"#
        ),
        r#"%(n = 3; names = "Anna Karenina+Iliad+Odyssey")"#
    );
    // the spelling it names answers
    assert_eq!(
        quiet(
            &d,
            r#"/books/* | ::title @| %(n = count; names = (join($_; "+")))"#
        ),
        r#"%(n = 3; names = "Anna Karenina+Iliad+Odyssey")"#
    );
    // At the head of a field of a record that stands right after the
    // pipe the call is the stage it would be alone (0.79, the
    // structured command): `join("+")` joins what the pipe passes,
    // and the spelling with the input first is one operand over,
    // the nested form.
    for names in [r#"join("+")"#, r#"join($_; "+")"#] {
        assert_eq!(
            quiet(
                &d,
                &format!("/books/* | ::title @| %(n = count; names = {names})")
            ),
            r#"%(n = 3; names = "Anna Karenina+Iliad+Odyssey")"#,
            "{names}"
        );
    }
    // a first operand that is a path or a list is the input it was
    // written as
    assert_eq!(
        quiet(&d, "/books/* | %(k = count(::tags); s = sum(@(1; 2)))"),
        "%(k = 2; s = 3) %(k = 1; s = 3) %(k = 1; s = 3)"
    );
    // A parenthesis that is a field of the fold's record is read as
    // the aggregate push reads its body (the user's ruling of
    // 2026-12-23, L128): `(percentile(50))` there is the command over
    // the partition, as it is at the field's head. Until 0.80 it was
    // refused, "'percentile(50)' takes its first operand for its
    // input: the input stands first, 'percentile($_; 50)'".
    // the spelling it names, and the call at the field's head
    for p in [
        "(percentile(50))",
        "(percentile($_; 50))",
        "percentile($_; 50)",
        "percentile(50)",
    ] {
        assert_eq!(
            quiet(
                &d,
                &format!(
                    "/books/* | .long(::pages > 250) | ::pages @|{{.long}} %($.long; p = {p})"
                )
            ),
            "%(long = true; p = 400.0) %(long = false; p = 200)",
            "{p}"
        );
    }
    let (_, err, ran) = qua(&d, "/books/* | ::pages @| %(t = (top(1)))");
    assert!(!ran);
    assert!(
        err.contains(
            "top takes a count or a rank range first: top(3; ::key), top(11..20; ::key), \
             top(-10; ::key); 'top(1)' takes its first operand for its input: the input stands \
             first, 'top($_; 1)'"
        ),
        "{err}"
    );
    // at the field's head it is refused as `@| top(1)` is
    let (_, err, ran) = qua(&d, "/books/* | ::pages @| %(t = top(1))");
    assert!(!ran);
    assert!(
        err.contains("top needs value-expression keys, e.g. top(::age)"),
        "{err}"
    );
    // at the field's head the reducer reads each member's as it
    // does after the aggregation pipe, and in a parenthesis there,
    // which is read as the aggregate push reads its body (the user's
    // ruling of 2026-12-23, L128). Until 0.80 the parenthesis was
    // refused: "does not hold it where '$.t' is read ...;
    // 'join(\" \"; --of=$.t)' takes its first operand for its input".
    for at in [r#"join(" "; --of=$.t)"#, r#"(join(" "; --of=$.t))"#] {
        assert_eq!(
            quiet(&d, &format!("/books/* | .t(::title) @| %(at = {at})")),
            r#"%(at = "Anna Karenina Iliad Odyssey")"#,
            "{at}"
        );
    }
}
