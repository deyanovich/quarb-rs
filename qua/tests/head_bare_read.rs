//! No bare read in an expression head (spec: Expression Head; ruling
//! 13 of 2026-11-06, widened by the user's ruling of 2026-11-28,
//! relayed by lang: "= followed by projectors is not a use case: =
//! can only start a query (no navigation), therefore there is
//! nothing to project from, the position is null"; "no projectors
//! unless you construct a record or a table then project it
//! downstream a pipe"). The head is the calculator's mode: values
//! before any navigation, no document, no node, no position. Only
//! the lone read was refused; under an operator it became a
//! projector and the arithmetic null, a constructor held it, and a
//! command's input or a comparison read the root's own property.
//! All are refused where the head itself would read them.

use std::path::PathBuf;

fn shelf(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-head-read-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("books.json"),
        r#"{"store":"Corner","books":[
            {"title":"Anna Karenina","pages":474,"stock":3},
            {"title":"Ivanhoe","pages":552,"stock":1},
            {"title":"Resurrection","pages":249,"stock":2}]}"#,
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

/// What `qua` printed, what it told, and whether it ran.
fn qua(dir: &std::path::Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(command_line(args))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

fn ok(dir: &std::path::Path, args: &[&str]) -> String {
    let (out, err, ran) = qua(dir, args);
    assert!(ran, "{args:?}: {err}");
    out
}

fn refused(dir: &std::path::Path, args: &[&str]) -> String {
    let (out, err, ran) = qua(dir, args);
    assert!(!ran, "{args:?} ran: {out}");
    err
}

/// The refusal, naming the read as written.
fn nothing_to_project(read: &str) -> String {
    format!(
        "'{read}': the expression head stands on no node and holds no topic yet: nothing to \
         project from — open the query with its path ('/html::lang'), read after a pipe ('= %(a = 1; b = 2) \
         | :a'), or keep a projector in a quarq ('q(::lang)')"
    )
}

#[test]
fn a_bare_read_is_refused_wherever_it_stands_in_the_head() {
    let d = shelf("refused");
    for (query, read) in [
        // alone, typed or not, on every rung, and the position's own
        ("= ::store", "::store"),
        ("= :a", ":a"),
        ("= :::name", ":::name"),
        ("= ::", "::"),
        ("= ::n<int>", "::n"),
        ("= $_", "$_"),
        // under an operator: it was a projector and the sum null
        ("= ::store + 1", "::store"),
        ("= $_ + 1", "$_"),
        ("= -::n", "::n"),
        ("= !::store", "::store"),
        (r#"= ::a ++ "x""#, "::a"),
        (r#"= ::nope ?? "d""#, "::nope"),
        ("= (::a > 1)", "::a"),
        ("= %(a = 1):b + ::c", "::c"),
        // a command's input: it read the root's own property
        ("= upper(::store)", "::store"),
        ("= (::store | upper)", "::store"),
        // an item or a field of a constructor: it was kept a projector
        ("= %(::Name; ::Age)", "::Name"),
        ("= @(1; ::a)", "::a"),
        ("= #(@(a); %(::x))", "::x"),
    ] {
        let err = refused(&d, &[query]);
        assert!(err.contains(&nothing_to_project(read)), "{query}: {err}");
    }
    // with a document named too: the head reads none
    let err = refused(&d, &["= ::store", "books.json"]);
    assert!(err.contains(&nothing_to_project("::store")), "{err}");
}

#[test]
fn what_the_head_keeps_and_what_reads_after_it() {
    let d = shelf("stands");
    for (query, answer) in [
        ("= 1 + 2", "3"),
        // the read after a pipe, of what the head constructed
        ("= %(a = 1; b = 2) | :a", "1"),
        ("= %(a = 1) | ++ %(b = :a + 1)", "%(a = 1; b = 2)"),
        // a projector to keep is a quarq's
        ("= q(::lang)", "::lang"),
        ("= q(%(::Name; ::Age))", "%(Name = ::Name; Age = ::Age)"),
    ] {
        assert_eq!(ok(&d, &[query]), answer, "{query}");
    }
    // a path as an operand reads a source, and the head has none: it
    // is refused, and the query that reads the stock opens with its
    // path (the user's ruling of 2026-12-22; until 0.80 it was a
    // subquery from the root, and answered 6)
    let err = refused(&d, &["= sum(/books/*::stock)", "books.json"]);
    assert!(
        err.contains(
            "'/books/*': a query that opens with an expression head, '= ...', reads no source \
             and navigates nowhere"
        ),
        "{err}"
    );
    assert_eq!(ok(&d, &["/books/*::stock @| sum", "books.json"]), "6");
    // the root's own property is read from the root, and that query
    // prints as it was written (the tree tells a head from the root
    // since 0.78: it printed `= ::store`, a text the parser refuses)
    assert_eq!(ok(&d, &["^ | ::store", "books.json"]), "Corner");
    assert_eq!(
        ok(&d, &["--expand", "^ | ::store", "books.json"]),
        "^ | ::store"
    );
}

#[test]
fn a_definition_behind_the_sign_is_judged_where_it_is_defined() {
    let d = shelf("defs");
    let hint = |name: &str| {
        format!(
            "(a definition's body is a path, a predicate or a pipeline; a value is defined \
             from a read and its pipe: 'def &{name}: ::pages | $_ div 1000;')"
        )
    };
    // a model that holds one does not load, for a query that never
    // uses it
    for (name, body, read) in [
        ("t", "= upper(::title)", "::title"),
        ("kp", "= ::pages div 1000", "::pages"),
        ("cols", "= %(::a; ::b)", "::a"),
        // the topic too: the model's definitions are read with the
        // run's word on it
        ("e", "= $_ + 1", "$_"),
    ] {
        let model = format!("{name}.model");
        std::fs::write(d.join(&model), format!("def &{name}: {body};\n")).unwrap();
        let err = refused(&d, &["--model", &model, "/books/*::title", "books.json"]);
        assert!(
            err.contains(&format!("in fragment '&{name}' body")),
            "{name}: {err}"
        );
        assert!(err.contains(&nothing_to_project(read)), "{name}: {err}");
        // the cure is a value's, a read and its pipe, not a
        // fragment's pipe
        assert!(err.contains(&hint(name)), "{name}: {err}");
    }
    // written in the query, the same
    let err = refused(
        &d,
        &["def &t: = upper(::title); /books/*::title", "books.json"],
    );
    assert!(err.contains("in fragment '&t' body"), "{err}");
    assert!(err.contains(&nothing_to_project("::title")), "{err}");
    // a quarq keeps the projectors, and a value's definition stands
    std::fs::write(d.join("q.model"), "def &cols: = q(%(::a; ::b));\n").unwrap();
    assert_eq!(
        ok(&d, &["--model", "q.model", "/books/*::title", "books.json"]),
        "Anna Karenina\nIvanhoe\nResurrection"
    );
    assert_eq!(ok(&d, &["def &one: = 1 + 2; = &one"]), "3");
}
