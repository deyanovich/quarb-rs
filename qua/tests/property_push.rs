//! The property push, `.::name` (the user's rulings of 2026-11-26):
//! the property of the thread's node pushed under the property's own
//! name, `.name(::name)` exactly, wherever a named push stands. Only
//! the property projection: `.:name` is the attaching push, and
//! `.:::name` is refused naming the long form. It is whole as
//! written: no body, record, quantifier or scope of its own. Where
//! the long form is refused the short one is.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-proppush-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("p.json"),
        r#"{"p":[{"severity":"high","first-name":"Ada","first name":"A","born":{"year":1815}},
                 {"severity":"low","first-name":"Bo","first name":"B","born":{"year":1900}},
                 {"severity":"high","first-name":"Cy","first name":"C","born":{"year":1950}}]}"#,
    )
    .unwrap();
    let db = rusqlite::Connection::open(dir.join("flights.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE airports (code TEXT PRIMARY KEY, city TEXT NOT NULL);
         INSERT INTO airports VALUES ('LHR', 'London'), ('JFK', 'New York'), ('CDG', 'Paris');
         CREATE TABLE flights (id INTEGER PRIMARY KEY, no TEXT NOT NULL,
           origin TEXT NOT NULL REFERENCES airports(code),
           dest TEXT NOT NULL REFERENCES airports(code));
         INSERT INTO flights VALUES (1, 'QB100', 'LHR', 'JFK'), (2, 'QB200', 'JFK', 'CDG');",
    )
    .unwrap();
    std::fs::write(
        dir.join("flights.model"),
        "ref /flights/*::origin --> /airports/*[::code = $];\n\
         ref /flights/*::dest --> /airports/*[::code = $];\n\
         edge /flights/*: ::origin -- ::dest as flight;\n",
    )
    .unwrap();
    dir
}

fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(args)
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

fn ok(dir: &Path, query: &str) -> String {
    let (out, err, ran) = qua(dir, &[query, "p.json"]);
    assert!(ran, "{query}: {err}");
    assert_eq!(err, "", "{query}");
    out
}

fn refused(dir: &Path, query: &str) -> String {
    let (out, err, ran) = qua(dir, &[query, "p.json"]);
    assert!(!ran, "{query} ran: {out}");
    err
}

#[test]
fn it_is_the_long_form() {
    let d = fixture("long");
    for (short, long) in [
        (
            "/p/* | .::severity | $.severity",
            "/p/* | .severity(::severity) | $.severity",
        ),
        (
            "/p/* | .::severity | .::first-name | %($.severity; $.first-name)",
            "/p/* | .severity(::severity) | .first-name(::first-name) | %($.severity; $.first-name)",
        ),
        // the count by group
        (
            "/p/* | .::severity @|{.severity} %($.severity; n = count)",
            "/p/* | .severity(::severity) @|{.severity} %($.severity; n = count)",
        ),
        // a name that is no word, quoted in both
        (
            r#"/p/* | .::"first name" | %."#,
            r#"/p/* | ."first name"(::"first name") | %."#,
        ),
        // after a projection the node's property still
        (
            "/p/* | ::born | .::severity | $.severity",
            "/p/* | ::born | .severity(::severity) | $.severity",
        ),
    ] {
        assert_eq!(ok(&d, short), ok(&d, long), "{short}");
    }
    assert_eq!(ok(&d, "/p/* | .::severity | $.severity"), "high low high");
    assert_eq!(
        ok(
            &d,
            "/p/* | .::severity @|{.severity} %($.severity; n = count)"
        ),
        r#"%(severity = "high"; n = 2) %(severity = "low"; n = 1)"#
    );
    // it is printed in the long form, which reads back
    let (expanded, _, _) = qua(
        &d,
        &["--expand", "/p/* | .::severity | $.severity", "p.json"],
    );
    assert_eq!(expanded, "/p/* | .severity(::severity) | $.severity");
    assert_eq!(
        ok(&d, "/p/* | .f(q(.::severity | $.severity)) | &$.f"),
        "high low high"
    );
}

#[test]
fn it_stands_where_a_named_push_stands() {
    let d = fixture("path");
    // in a path's group, as the path walks
    assert_eq!(ok(&d, "/p/*(/born .::year) | $.year"), "1815 1900 1950");
    assert_eq!(
        ok(&d, "/p/*(/born .::year) | $.year"),
        ok(&d, "/p/*(/born .year(::year)) | $.year")
    );
    // in a walk: the codes on the way
    let walk = |q: &str| {
        let (out, err, ran) = qua(&d, &["--model", "flights.model", q, "flights.db"]);
        assert!(ran, "{q}: {err}");
        out
    };
    assert_eq!(walk("/airports/LHR(->flight .::code)+ | $.code"), "JFK CDG");
    assert_eq!(
        walk("/airports/LHR(->flight .::code){1;2} | @($.code; ::city)"),
        walk("/airports/LHR(->flight .code(::code)){1;2} | @($.code; ::city)")
    );
    assert_eq!(
        walk("/airports/LHR(->flight .::code){2} | %."),
        "%(code = \"CDG\")"
    );
}

#[test]
fn what_is_no_property_push_is_refused() {
    let d = fixture("refusals");
    let told = |q: &str, why: &str| {
        let e = refused(&d, q);
        assert!(e.contains(why), "{q}: {e}");
    };
    // only the property projection
    told(
        "/p/* | .:::name",
        "'.:::name' is no push: the property push reads a property, '.::name'; a fact of the \
         adapter is pushed in the long form, '.name(:::name)'",
    );
    // (`.:name` is the attaching push, as it was)
    assert_eq!(ok(&d, "/p/*[1] | .:severity | $.severity"), "/p/1");
    // it names its property
    for q in ["/p/* | .::", "/p/* | .:: severity"] {
        told(
            q,
            "a property push names the property it reads and pushes under that name: '.::name' \
             is '.name(::name)'; the node's own value is pushed under a name of yours, \
             '.name(::)'",
        );
    }
    // where the long form is refused the short one is
    told(
        "/p/* | .::9lives",
        "a push name starts with a letter ('.::name'); quote any other ('.::\"9lives\"')",
    );
    // whole as written
    for q in ["/p/* | .::severity(1)", "/p/* | .::severity{2}"] {
        told(
            q,
            "a property push is whole as written: '.::severity' is '.severity(::severity)'; a \
             body, a record, a quantifier or a scope of its own is written in the long form",
        );
    }
}
