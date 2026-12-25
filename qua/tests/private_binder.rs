//! The private binder (the user's rulings of 2026-11-25): a binder
//! written with the fragment sigil after its dot, `.&t`, read
//! `$.&t`; rounded `.=t` and `(.=t)`; a mark `.&m` read `$$.&m`,
//! rounded `((=m))`. It is the local of the piece it is written in:
//! a quarq (fresh per literal, a nested quarq sharing the outer's),
//! a `def`'s body (fresh per splice), a macro's template (fresh per
//! expansion, never invited). Every named push takes it but the
//! session's. It is additive: a plain binder is what it was.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-private-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("b.json"),
        r#"{"books":[{"title":"Anna Karenina","year":1877},{"title":"Iliad","year":-750}]}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("d.defs"),
        "def &d: | .&t($_ * 2) | $.&t + 1;\n\
         macro &m($v): q(| .&t($v) | $.&t + 1);\n\
         macro &y($p): q(| .m | /title | $$.m::year);\n\
         macro &pm($p): q(| .&m | /title | $$.&m::year);\n",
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

/// The answer and the error stream, with whether it ran.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(command_line(&[args, &["b.json"]].concat()))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let (out, err, ran) = qua(dir, args);
    assert!(ran, "{args:?}: {err}");
    assert_eq!(err, "", "{args:?}");
    out
}

fn refused(dir: &Path, args: &[&str]) -> String {
    let (_, err, ran) = qua(dir, args);
    assert!(!ran, "{args:?} ran");
    err
}

#[test]
fn a_quarq_has_locals() {
    let d = fixture("quarq");
    // the local, and the thread's own `.t` beside it untouched
    assert_eq!(
        ok(&d, &["= 5 | .f(q(.&t($_ * 2) | $.&t + 1)) | 7 | &$.f"]),
        "15"
    );
    assert_eq!(
        ok(
            &d,
            &["= 5 | .t(100) | .f(q(.&t($_ * 2) | $.&t + 1)) | 7 | &$.f | @($_; $.t)"]
        ),
        "@(15; 100)"
    );
    // it is no regula of the named view, and the quarq prints as it
    // was written, so that it reads back
    assert_eq!(
        ok(&d, &["= 5 | .f(q(.&t($_ * 2) | $.&t + 1)) | 7 | &$.f | %."]),
        "%(f = q(.&t($_ * 2) | $.&t + 1))"
    );
    assert_eq!(ok(&d, &["= q(.&t(1) | $.&t)"]), "q(.&t(1) | $.&t)");
    assert_eq!(ok(&d, &["= q(.&t(1) | $.&t) | :unq"]), ".&t(1) | $.&t");
    assert_eq!(
        ok(&d, &["--expand", "= 5 | .f(q(.&t(1) | $.&t)) | &$.f"]),
        "= 5 | .f(q(.&t(1) | $.&t)) | &$.f"
    );
    // the rounded spellings: `=` for the sigil, the read in its
    // parentheses
    assert_eq!(
        ok(&d, &["= 5 | .f(q(.=t($_ * 2) | (.=t) + 1)) | 7 | &$.f"]),
        "15"
    );
    // fresh per literal: one quarq does not read another's
    assert_eq!(
        ok(
            &d,
            &["= 5 | .f(q(.&t(1) | $.&t)) | .g(q(.&t(2) | $.&t)) | @(1&$.f; 1&$.g)"]
        ),
        "@(1; 2)"
    );
    assert_eq!(
        ok(
            &d,
            &[r#"= 5 | .f(q(.&t(1))) | .g(q($.&t ?? "none")) | &$.f | &$.g"#]
        ),
        "none"
    );
    // a nested quarq reads the outer's, and overwrites it by pushing
    assert_eq!(
        ok(
            &d,
            &["= 5 | .f(q(.&t(1) | .g(q($.&t + 1 | .&t)) | &$.g | $.&t)) | &$.f"]
        ),
        "2"
    );
}

/// A recall by name names a record's field as the name was written:
/// a private binder without its mark, a fresh name without its
/// number. (The key was the name as the engine holds it, control
/// characters and all: `%($.&t)` printed `%("1t" = 1)`.)
#[test]
fn a_recall_names_a_field_as_it_was_written() {
    let d = fixture("field");
    assert_eq!(
        ok(
            &d,
            &["= 5 | .f(q(.&t(1) | .&u(2) | %($.&t; $.&u; s = $.&t + $.&u))) | &$.f"]
        ),
        "%(t = 1; u = 2; s = 3)"
    );
    // the written name is the field's, so a second field of the
    // name is refused as any is
    let e = refused(&d, &["= 5 | .f(q(.&t(1) | %($.&t; t = 2))) | &$.f"]);
    assert!(e.contains("record names the field 't' twice"), "{e}");
    // a definition's local, and a template's own plain binder
    assert_eq!(
        ok(&d, &["--defs", "d.defs", "= 5 | &d | %(v = $_)"]),
        "%(v = 11)"
    );
    std::fs::write(
        d.join("k.defs"),
        "def &k: | .&t($_ * 2) | %($.&t);\n\
         macro &r($v): q(| .t($v) | %($.t; n = 1));\n",
    )
    .unwrap();
    assert_eq!(ok(&d, &["--defs", "k.defs", "= 5 | &k"]), "%(t = 10)");
    assert_eq!(
        ok(&d, &["--defs", "k.defs", "/books/*[1] | &r(::title)"]),
        "%(t = \"Anna Karenina\"; n = 1)"
    );
}

#[test]
fn a_definition_has_locals_fresh_at_each_use() {
    let d = fixture("defs");
    let defs = ["--defs", "d.defs"];
    let with = |q: &'static str| [&defs[..], &[q]].concat();
    let expanded = |q: &'static str| [&defs[..], &["--expand", q]].concat();
    // a `def`'s body: fresh per splice
    assert_eq!(
        ok(&d, &with("= 5 | .t(100) | &d | @($_; $.t)")),
        "@(11; 100)"
    );
    assert_eq!(
        ok(&d, &expanded("= 5 | &d | &d")),
        "= 5 | .t·1($_ * 2) | $.t·1 + 1 | .t·2($_ * 2) | $.t·2 + 1"
    );
    // a macro's template: fresh per expansion, whatever is passed
    assert_eq!(ok(&d, &with("/books/* | &m(::year)")), "1878\n-749");
    assert_eq!(
        ok(&d, &expanded("/books/* | &m(::year) | &m(::year)")),
        "/books/* | .t·1(::year) | $.t·1 + 1 | .t·2(::year) | $.t·2 + 1"
    );
    // a template's mark, private and plain: the read goes with its
    // binder. (The plain one was renamed at the graft and its read
    // left as written: "no push '.m' before this point; the regulae
    // are .m·1".)
    assert_eq!(ok(&d, &with("/books/* | &pm(::title)")), "1877\n-750");
    assert_eq!(ok(&d, &with("/books/* | &y(::title)")), "1877\n-750");
    assert_eq!(
        ok(&d, &expanded("/books/* | &pm(::title) | &pm(::title)")),
        "/books/* | .m·1 | /title | $$.m·1::year | .m·2 | /title | $$.m·2::year"
    );
}

#[test]
fn every_named_push_takes_it() {
    let d = fixture("pushes");
    // a mark, read by its sigil and rounded; out of the marks' view
    for q in [
        "/books/* | .f(q(.&m | /title | $$.&m::year)) | &$.f",
        "/books/* | .f(q(.&m | /title | ((=m))::year)) | &$.f",
        "/books/* | .f(q(.=m | /title | $$.&m::year)) | &$.f",
    ] {
        assert_eq!(ok(&d, &[q]), "1877\n-750", "{q}");
    }
    assert_eq!(
        ok(
            &d,
            &["/books/* | .f(q(.=m | /title | %(y = $$.&m::year; marks = %%.))) | &$.f"]
        ),
        "%(y = 1877; marks = %())\n%(y = -750; marks = %())"
    );
    // a record push, an aggregate push, a quarq held in one, a
    // quantified push (after a command, and heading the body)
    assert_eq!(ok(&d, &["= 5 | .f(q(.&r%(a = $_) | $.&r:a)) | &$.f"]), "5");
    assert_eq!(
        ok(&d, &["= @(1; 2; 3) | .f(q(... @| .&s(sum) | $.&s)) | &$.f"]),
        "6"
    );
    assert_eq!(
        ok(&d, &["= 5 | .f(q(.&q(q($_ + 1)) | 9 | &$.&q)) | &$.f"]),
        "10"
    );
    assert_eq!(
        ok(
            &d,
            &["= 5 | .f(q(abs | .&acc(($.&acc ?? 0) + $_){3} | $.&acc)) | &$.f"]
        ),
        "15"
    );
    assert_eq!(ok(&d, &["= 5 | .f(q(.&t(1){2} | $.&t)) | &$.f"]), "1");
    // the attaching push and its read; out of the node's record
    assert_eq!(
        ok(&d, &["/books/* | .f(q(.:&n(::year) | $$_:.&n)) | &$.f"]),
        "1877\n-750"
    );
    assert_eq!(
        ok(
            &d,
            &["/books/* | .f(q(.:&n(1) | %(a = :.&n; all = :%.))) | &$.f"]
        ),
        "%(a = 1; all = %())\n%(a = 1; all = %())"
    );
}

#[test]
fn it_is_refused_where_it_means_nothing() {
    let d = fixture("refusals");
    // the bare text of a query
    for (q, name) in [
        ("= 5 | .&t(3) | $.&t", "t"),
        ("= 5 | .&m", "m"),
        ("/books/* | .:&n(1)", "n"),
    ] {
        let e = refused(&d, &[q]);
        assert!(
            e.contains(&format!(
                "'.&{name}' is a private binder and means nothing outside a quarq or a \
                 definition's body: write it in a 'q(…)', where it is the quarq's local, or in \
                 a 'def' or a macro's template, or push the plain '.{name}'"
            )),
            "{q}: {e}"
        );
    }
    // the read's rounded spelling is the parenthesized one alone
    let e = refused(&d, &["= 5 | $.=t"]);
    assert!(e.contains("'=' is an operator"), "{e}");
    // a constructor and an overwrite do not set it
    for q in [
        r#"= syntax:node("push"; %(name = "t"; private = true))"#,
        "= q(.t(1)) | ++! %(private = true)",
    ] {
        let e = refused(&d, &[q]);
        assert!(
            e.contains(
                "a private binder takes its name where it is written, in a 'q(…)' or a \
                 definition: 'private' is read, not set"
            ),
            "{q}: {e}"
        );
    }
}

/// Reflection: the name as written, without the sigil and without
/// the fresh number, and the property `private` (vocabulary 6).
#[test]
fn it_reflects_under_its_written_name() {
    let d = fixture("reflection");
    std::fs::write(
        d.join("q.quarb"),
        "/row | .f(q(.&t(::a) | $.&t + 1 | .&m)) | &$.f\n",
    )
    .unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .current_dir(&d)
        .args([
            "//*[::private] | %(k = :name; n = ::name; r = ::ref; p = ::private)",
            "q.quarb",
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "%(k = \"subcontext\"; n = \"t\"; r = null; p = true)\n\
         %(k = \"recall\"; n = null; r = \"\\$.t\"; p = true)\n\
         %(k = \"push\"; n = \"m\"; r = null; p = true)",
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A name an argument brings is the caller's (spec: "no argument
/// invites it, and every expansion gives it a fresh name whatever the
/// invocation spells, so a template's temporary is safe from a caller
/// whose own regula has its name and who passes it"). A body's
/// private binders were named after its arguments stood in it, so a
/// caller that was itself a definition's body or a quarq, whose own
/// private names still waited for their number, saw its `$.&t` take
/// the callee's: it read the callee's regula, or none (the review of
/// 2026-12-17, syntax B1).
#[test]
fn a_name_an_argument_brings_is_the_callers() {
    let d = fixture("argument");
    // a pipeline fragment, called from a definition's body
    assert_eq!(
        ok(
            &d,
            &["def &f($x): | .&t(100) | $x; def &g: | .&t(1) | &f($.&t); /books/* | &g"]
        ),
        "1\n1"
    );
    assert_eq!(
        ok(
            &d,
            &["def &f($x): | .&t(100) | $x; def &g: | .&u(1) | &f($.&u); /books/* | &g"]
        ),
        "1\n1"
    );
    // from a quarq, whose locals wait for the literal to close
    assert_eq!(
        ok(
            &d,
            &["def &g($x): | .&t(100) | $x; = 5 | .f(q(.&t(1) | &g($.&t))) | &$.f"]
        ),
        "1"
    );
    assert_eq!(
        ok(
            &d,
            &["def &g($x): | .&t(100) | $x; = 5 | .f(q(.&u(1) | &g($.&u))) | &$.f"]
        ),
        "1"
    );
    // a query fragment, at the head of a subcontext's body
    assert_eq!(
        ok(
            &d,
            &["def &p($x): /books/* | .&t(100) | $x; \
               def &o: | .&t(1) | .r(&p($.&t) @| sum) | $.r; ^ | 5 | &o"]
        ),
        "2"
    );
    assert_eq!(
        ok(
            &d,
            &["def &p($x): /books/*[::year > $x] | .&t(::year) | $.&t; \
               def &o: | .&t(0) | .r(&p($.&t) @| count) | $.r; ^ | 5 | &o"]
        ),
        "1"
    );
    assert_eq!(
        ok(
            &d,
            &["def &p($x): /books/* | .&t(100) | $x; \
               ^ | 5 | .f(q(.&t(1) | .r(&p($.&t) @| sum) | $.r)) | &$.f"]
        ),
        "2"
    );
    // each keeps its own number
    assert_eq!(
        ok(
            &d,
            &[
                "--expand",
                "def &f($x): | .&t(100) | $x; def &g: | .&t(1) | &f($.&t); /books/* | &g"
            ]
        ),
        "/books/* | .t·2(1) | .t·1(100) | $.t·2"
    );
    // a plain name of the caller was safe, and is
    assert_eq!(
        ok(
            &d,
            &["def &f($x): | .&t(100) | $x; /books/* | .t(1) | &f($.t)"]
        ),
        "1\n1"
    );
}

/// The braces of a string and of a quarq read a private regula by
/// the dot alone, `${.&t}`, as they read a plain one (the user's
/// ruling of 2026-11-29, "${.2} should be the shorter spelling, just
/// like ${.n} is"). They spliced the text of the dot, the private
/// mark and the name, where the deprecation of `${$.&t}` advises
/// that spelling and the printer of a quarq writes it (the review of
/// 2026-12-17, syntax B2).
#[test]
fn the_braces_read_a_private_regula() {
    let d = fixture("braces");
    assert_eq!(
        ok(&d, &["def &f: | .&t | \"${.&t}!\"; = \"Iliad\" | &f"]),
        "Iliad!"
    );
    assert_eq!(
        ok(&d, &["= \"Iliad\" | .f(q(.&t | \"${.&t}!\")) | &$.f"]),
        "Iliad!"
    );
    // before a glued bash operator
    assert_eq!(
        ok(
            &d,
            &["def &f: | .&t | \"a ${.&t:-none} b\"; = \"Iliad\" | &f"]
        ),
        "a Iliad b"
    );
    assert_eq!(
        ok(
            &d,
            &["def &f: | .&t(null) | \"a ${.&t:-none} b\"; = \"Iliad\" | &f"]
        ),
        "a none b"
    );
    // the deprecated doubled form answers the same, and the spelling
    // its warning gives is the one that works
    let (out, err, ran) = qua(&d, &["def &f: | .&t | \"${$.&t}!\"; = \"Iliad\" | &f"]);
    assert!(ran, "{err}");
    assert_eq!(out, "Iliad!");
    assert!(
        err.contains("a regula is spliced with the dot alone inside the braces, '${.&t}'"),
        "{err}"
    );
    // a quarq prints the dot form, and the print answers as the
    // source does
    let printed = ok(
        &d,
        &[
            "--expand",
            "/books/*/title | .f(q(.&t | \"${$.&t}!\")) | &$.f",
        ],
    );
    assert_eq!(printed, "/books/*/title | .f(q(.&t | \"${.&t}!\")) | &$.f");
    assert_eq!(
        ok(&d, &[printed.as_str()]),
        "/books/1/title!\n/books/2/title!"
    );
}

/// A binder read in a table's cell or a record array's is renamed
/// with its push. The renamer ended in a wildcard that the two
/// literals fell into, so the read kept its written name beside a
/// push that had taken its fresh one: "no push '.t' in the query; the
/// regulae are .t·1" for a definition's private binder, a quarq's
/// and a macro's own (the review of 2026-12-17, syntax B8).
#[test]
fn a_binder_read_in_a_table_is_renamed_with_its_push() {
    let d = fixture("table");
    let table = "#(@(a; b);\n  %(1877; 1))";
    for q in [
        "def &f: | .&t(::year) | #(@(a; b); %(a = $.&t; b = 1)); /books/1 | &f",
        "macro &m: q(| .t(::year) | #(@(a; b); %(a = $.t; b = 1))); /books/1 | &m",
        "/books/1 | .f(q(.&t(::year) | #(@(a; b); %(a = $.&t; b = 1)))) | &$.f",
    ] {
        assert_eq!(ok(&d, &[q]), table, "{q}");
    }
    // a row that is a list, and the array of records
    assert_eq!(
        ok(
            &d,
            &["def &f: | .&t(::year) | #(@(1; $.&t)); /books/1 | &f"]
        ),
        "#(@(1; 1877))"
    );
    assert_eq!(
        ok(
            &d,
            &["def &f: | .&t(::year) | @%(@(a; b); %(a = $.&t; b = 1)); /books/1 | &f"]
        ),
        "@(%(a = 1877; b = 1))"
    );
}

/// What an expansion prints reads back (the lens says "run the
/// printed text again"). A fresh name is written with the middle dot,
/// `t·1`, and its push parsed, while its read after `$.`, after `:.`
/// and in a string's braces was refused or cut at the dot (the review
/// of 2026-12-17, syntax B9).
#[test]
fn an_expansion_reads_back() {
    let d = fixture("readback");
    for (q, printed, answer) in [
        (
            "def &f: | .&t(::year) | $.&t + 1; /books/* | &f",
            "/books/* | .t·1(::year) | $.t·1 + 1",
            "1878\n-749",
        ),
        (
            "def &f: | .:&t(::year) | :.&t; /books/* | &f",
            "/books/* | .:t·1(::year) | :.t·1",
            "1877\n-750",
        ),
        (
            "macro &m: q(.t(2) | $.t); = 1 | &m",
            "= 1 | .t·1(2) | $.t·1",
            "2",
        ),
    ] {
        assert_eq!(ok(&d, &[q]), answer, "{q}");
        assert_eq!(ok(&d, &["--expand", q]), printed, "{q}");
        assert_eq!(ok(&d, &[printed]), answer, "{printed}");
    }
    // in a string the braces read the name whole
    assert_eq!(ok(&d, &["= 1 | .t·1 | \"${.t·1}!\""]), "1!");
    // and the bare form keeps its rule: the middle dot after a bare
    // `$.name` is the text's
    assert_eq!(ok(&d, &["= 1 | .t | \"$.t·1!\""]), "1·1!");
}
