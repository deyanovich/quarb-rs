//! Three rulings of 2026-11-24 ("1. nothing everywhere; 2. yes; 3.
//! retire it"), held on the `qua` program:
//!
//! - a query that ends in a session push prints nothing, in every
//!   host;
//! - the plain spelling of the thread filter, `| [cond]`, gets both
//!   checks of its canonical twin `@| [cond]`: the written-list guard
//!   and LONE_LIST;
//! - the leaf anchor, `name$`, is retired for the test `[:is-leaf]`.

use std::path::PathBuf;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-rulings1124-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("rows.json");
    std::fs::write(
        &file,
        r#"{"rows": [
            {"n": 1, "v": [10, 20, 30, 40]},
            {"n": 2, "v": [60, 70, 80, 90]},
            {"n": 3, "v": []}]}"#,
    )
    .unwrap();
    file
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

/// Whether the run answered, its output, its diagnostics.
fn qua(args: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(command_line(args))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

/// A query that ends in a session push prints nothing: the push has
/// the value. (`qua` and the quai prompt printed it, the
/// notebook runner no line.) In the middle of a pipeline the push
/// passes the topic on; a body in parentheses that ends in one hands
/// its value to what stands around it; a capsa push prints as ever.
#[test]
fn a_query_that_ends_in_a_session_push_prints_nothing() {
    let f = fixture("push");
    let f = f.to_str().unwrap();
    for q in ["^ | 5 | ,x", "/rows/*::n | ,x"] {
        let (ok, out, err) = qua(&[q, f]);
        assert!(ok, "{q}: {err}");
        assert_eq!((out.as_str(), err.as_str()), ("", ""), "{q}");
    }
    for (q, printed) in [
        ("= 5 | ,x | $_ + 1", "6\n"),
        ("= 5 | .x", "5\n"),
        ("= 1 | (5 | ,x)", "5\n"),
        ("/rows/*::n | ,x @| count", "3\n"),
    ] {
        let (ok, out, err) = qua(&[q, f]);
        assert!(ok, "{q}: {err}");
        assert_eq!(out, printed, "{q}");
    }
}

/// The plain spelling of the thread filter after a written list is
/// refused as the canonical one is, named as it was written; and
/// inside parentheses, handed one thread that holds a list, it tells
/// LONE_LIST as the canonical one does. At the top of the query the
/// filter judges the thread, and says nothing.
#[test]
fn the_plain_filter_gets_the_canonical_filters_checks() {
    let f = fixture("filter");
    let f = f.to_str().unwrap();
    let (ok, _, err) = qua(&["= (@(1; 2; 3) | [> 1])"]);
    assert!(!ok);
    assert!(
        err.contains(
            "'(@(1; …) | [$_ > 1])': a list written there is one thread, and a bracket after a \
             pipe selects among threads; the bracket on the list reads it, '@(1; …)[$_ > 1]', \
             and '| ... @| [$_ > 1]' opens it into threads first"
        ),
        "{err}"
    );
    let (ok, _, err) = qua(&["= (@(1; 2; 3) @| [> 1])"]);
    assert!(!ok);
    assert!(err.contains("and '@|' selects among threads"), "{err}");
    // one thread holding a list, inside parentheses
    let plain = qua(&["/rows/* | (::v | [count > 2])", f]);
    let canonical = qua(&["/rows/* | (::v @| [count > 2])", f]);
    assert!(plain.0, "{}", plain.2);
    assert_eq!(plain.1, "@(10; 20; 30; 40)\n@(60; 70; 80; 90)\nnull\n");
    assert_eq!(plain, canonical);
    assert!(
        plain.2.contains(
            "warning LONE_LIST (pipeline): '@| [(count) > 2]' inside parentheses was handed \
             one thread holding a list 3 times"
        ),
        "{}",
        plain.2
    );
    // at the top of the query the thread is judged, and nothing said
    let (ok, out, err) = qua(&["/rows/* | ::v | [count > 2]", f]);
    assert!(ok && err.is_empty(), "{err}");
    assert_eq!(out, "@(10; 20; 30; 40)\n@(60; 70; 80; 90)\n");
}

/// The leaf anchor is refused with the test that says the same, at
/// the end of a path and inside a group; the test answers what the
/// anchor answered; `$|` after a step is the map pipe as ever;
/// and the step constructor takes no third operand.
#[test]
fn the_leaf_anchor_is_retired_for_the_leaf_test() {
    let f = fixture("leaf");
    let f = f.to_str().unwrap();
    for (q, step) in [
        ("//*$ @| count", "//*"),
        ("/rows/*/v/*$", "/*"),
        ("/rows/1(/v$ | /n)", "/v"),
    ] {
        let (ok, _, err) = qua(&[q, f]);
        assert!(!ok, "{q}");
        assert!(
            err.contains(&format!(
                "'{step}$' is retired: a node with no children is '[:is-leaf]', \
                 '{step}[:is-leaf]'"
            )),
            "{q}: {err}"
        );
    }
    let (ok, out, err) = qua(&["//*[:is-leaf] @| count", f]);
    assert!(ok, "{err}");
    assert_eq!(out, "12\n");
    let (ok, out, err) = qua(&["/rows/1::v $| $_ + 1", f]);
    assert!(ok, "{err}");
    assert_eq!(out, "@(11; 21; 31; 41)\n");
    // the constructor
    let (ok, out, _) = qua(&[r#"= syntax:step("/"; "a")"#]);
    assert!(ok);
    assert_eq!(out, "q(/a)\n");
    for q in [
        r#"= syntax:step("/"; "a"; true)"#,
        r#"= syntax:node("step"; %(axis = "/"; matcher = "a"; leaf = true))"#,
    ] {
        let (ok, _, err) = qua(&[q]);
        assert!(!ok, "{q}");
        assert!(
            err.contains(
                "syntax:step: the leaf anchor is retired: build the predicate, '[:is-leaf]', \
                 beneath the step"
            ),
            "{q}: {err}"
        );
    }
    // the manual's page of the glyph names the successor
    let (ok, out, _) = qua(&["man", "$"]);
    assert!(ok);
    assert!(
        out.starts_with(
            "$ — leaf anchor\n  kind      retired\n  see       : — core field projection"
        ),
        "{out}"
    );
}

/// `map`'s `--to` on a part the structure lacks (ruling 2026-11-24:
/// "1. map shoud refuse reading inexistant fields/columns, but
/// writing is fine. 2. Same for records."). A body that computes from
/// the row, or from nothing of the structure, writes the column or
/// the field, appended last. A body that reads the cell it names (a
/// command, an operator-first form, the topic written out) has none
/// to read there and is refused, the message naming the header or
/// the fields. (A reading body mapped a column of nulls into a table,
/// and a record passed over a name it lacked without a word.)
#[test]
fn map_writes_a_part_that_is_not_there_and_refuses_to_read_it() {
    let table = r#"= #(@(name; age); %("Ada"; 36); %("Bo"; 17))"#;
    let record = r#"= %(name = "walk"; t = 90)"#;
    for (q, answer) in [
        (
            format!("{table} | map((:age > 30); --to=:senior)"),
            "#(@(name; age; senior);\n  %(\"Ada\"; 36; true);\n  %(\"Bo\"; 17; false))\n",
        ),
        (
            format!("{table} | map(0; --to=:n)"),
            "#(@(name; age; n);\n  %(\"Ada\"; 36; 0);\n  %(\"Bo\"; 17; 0))\n",
        ),
        (
            format!("{record} | map((:t * 2); --to=:double)"),
            "%(name = \"walk\"; t = 90; double = 180)\n",
        ),
        (
            format!("{record} | map(7; --to=:k)"),
            "%(name = \"walk\"; t = 90; k = 7)\n",
        ),
        // a part that is there is mapped as before, by a body of
        // either kind
        (
            format!("{record} | map(upper; --to=:name)"),
            "%(name = \"WALK\"; t = 90)\n",
        ),
        (
            format!("{table} | map(+ 1; --to=:age)"),
            "#(@(name; age);\n  %(\"Ada\"; 37);\n  %(\"Bo\"; 18))\n",
        ),
    ] {
        let (ok, out, err) = qua(&[&q]);
        assert!(ok, "{q}: {err}");
        assert_eq!((out.as_str(), err.as_str()), (answer, ""), "{q}");
    }
    for (q, told) in [
        (
            format!("{table} | map(upper; --to=:nothing)"),
            "map: no column 'nothing' (the header: name, age)",
        ),
        (
            format!("{table} | map(?? 0; --to=:nothing)"),
            "map: no column 'nothing' (the header: name, age)",
        ),
        (
            format!("{table} | map(($_ ?? 1); --to=:nothing)"),
            "map: no column 'nothing' (the header: name, age)",
        ),
        (
            format!("{record} | map(upper; --to=:nothing)"),
            "map: no field 'nothing' (the fields: name, t)",
        ),
        (
            format!("{record} | map(+ 1; --to=:nothing)"),
            "map: no field 'nothing' (the fields: name, t)",
        ),
    ] {
        let (ok, out, err) = qua(&[&q]);
        assert!(!ok, "{q}: expected a refusal, got {out:?}");
        assert!(err.contains(told), "{q}: {err}");
        assert!(
            err.contains("the body reads the cell it names"),
            "{q}: {err}"
        );
    }
}

/// `v[&::n]`, the dereferenced projection (the user, 2026-11-24: "we
/// could make it work with an explicit syntax by dereferencing the
/// projector: ::tags[&::n]"): the projection after `&` is read once,
/// on the thread that holds the value, and its number is the ordinal
/// the brackets pick by; a list of numbers is an ordinal list; it
/// stands in arithmetic, negated, and as a range's bound, and a value
/// that is no number is refused there. In a condition of the brackets
/// the form is refused ("Yes, withdraw the condition case"): written
/// bare there, a projection reads the thread's node already, each
/// item or row judged against it. At a step and after a pipe the form
/// is refused too ("Step's &: leave step form refused for now").
/// Alone in the brackets, `::options[::answer]`, the bare projection
/// is a flag asked of each item.
#[test]
fn a_dereferenced_projection_gives_the_brackets_their_ordinal() {
    let dir = std::env::temp_dir().join(format!("quarb-rulings1124-{}-deref", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("quiz.json");
    std::fs::write(
        &file,
        r#"{"quiz": [
 {"q": "capital of Greece", "options": ["Rome", "Athens", "Sparta"], "answer": 2, "pair": [1, 3], "label": "x", "keep": "Athens", "limit": 15},
 {"q": "author of Anna Karenina", "options": ["Tolstoy", "Dante"], "answer": 1, "pair": [2, 1], "label": "y", "keep": "Dante", "limit": 30}]}"#,
    )
    .unwrap();
    let f = file.to_str().unwrap();
    for (q, answer) in [
        ("/quiz/*::options[&::answer]", "Athens\nTolstoy\n"),
        ("/quiz/* | ::options[&::answer]", "Athens\nTolstoy\n"),
        ("/quiz/* | ::options[&::answer + 1]", "Sparta\nDante\n"),
        ("/quiz/* | ::options[-&::answer]", "Athens\nDante\n"),
        (
            "/quiz/* | ::options[..(&::answer)]",
            "@(\"Rome\"; \"Athens\")\n@(\"Tolstoy\")\n",
        ),
        // a list of numbers is an ordinal list, in its order
        (
            "/quiz/* | ::options[&::pair]",
            "@(\"Rome\"; \"Sparta\")\n@(\"Dante\"; \"Tolstoy\")\n",
        ),
        (
            "/quiz/* | %(::q; pick = ::options[&::answer])",
            "%(q = \"capital of Greece\"; pick = \"Athens\")\n%(q = \"author of Anna Karenina\"; pick = \"Tolstoy\")\n",
        ),
        // the bare projection is a flag asked of each item: the items
        // are texts and read nothing, the brackets hold for the list
        (
            "/quiz/* | ::options[::answer]",
            "@(\"Rome\"; \"Athens\"; \"Sparta\")\n@(\"Tolstoy\"; \"Dante\")\n",
        ),
        // in a condition the projection is written bare and reads the
        // thread's node: each item is judged against it
        (
            "/quiz/* | ::options[$_ = ::keep]",
            "@(\"Athens\")\n@(\"Dante\")\n",
        ),
        (
            "/quiz/* | ::options[$_ != ::keep]",
            "@(\"Rome\"; \"Sparta\")\n@(\"Tolstoy\")\n",
        ),
        (
            "/quiz/* | ::options[$ord <= ::answer]",
            "@(\"Rome\"; \"Athens\")\n@(\"Tolstoy\")\n",
        ),
        // and each row of a table, the node's property beside the
        // row's cell
        (
            "/quiz/* | .t(#(@(name; price); %(\"a\"; 10); %(\"b\"; 20); %(\"c\"; 40))) \
             | $.t[:price > ::limit] | $_:name",
            "@(\"b\"; \"c\")\n@(\"c\")\n",
        ),
    ] {
        let (ok, out, err) = qua(&[q, f]);
        assert!(ok, "{q}: {err}");
        assert_eq!((out.as_str(), err.as_str()), (answer, ""), "{q}");
    }
    let (ok, out, _) = qua(&["--expand", "/quiz/* | ::options[&::answer + 1]", f]);
    assert!(ok);
    assert_eq!(
        out.lines().next(),
        Some("/quiz/* | ::options[&::answer + 1]")
    );
    for (q, told) in [
        (
            "/quiz/* | ::options[&::label]",
            "'[&::label]': the dereferenced projection reads \"x\", and the brackets take an \
             ordinal from it, a number or a list of numbers",
        ),
        (
            "/quiz/* | ::options[&::missing]",
            "'[&::missing]': the dereferenced projection reads null",
        ),
        (
            "/quiz/*/options/*[&::answer]",
            "'&::answer' is read once for a value's brackets, where an ordinal stands",
        ),
        (
            "/quiz/* @| [&::answer]",
            "At a step and after a pipe the form is not read",
        ),
        // in a condition of a value's brackets: refused, the line
        // naming the bare projection that reads the same there
        (
            "/quiz/* | ::options[$_ = &::keep]",
            "In a condition of such brackets the projection written bare reads the thread's \
             node already, 'v[$_ = ::keep]'",
        ),
        (
            "/quiz/* | ::options[$_ = &::keep]",
            "error SYNTAX (query): parse error: '&::keep' is read once for a value's brackets",
        ),
        // a step's bracket written inside a value's brackets is a step's
        (
            "/quiz/* | ::options[(/x[&::answer])]",
            "error SYNTAX (query): parse error: '&::answer' is read once for a value's brackets",
        ),
    ] {
        let (ok, out, err) = qua(&[q, f]);
        assert!(!ok, "{q}: expected a refusal, got {out:?}");
        assert!(err.contains(told), "{q}: {err}");
    }
    // Found on the way: a negated register in a value's brackets is
    // the ordinal counted from the end, as `v[0 - $.k]` is. It was
    // judged once for its truth and answered the value whole.
    for (q, answer) in [
        ("= @(10; 20; 30) | .k(1) | $_[-$.k]", "30\n"),
        ("= @(10; 20; 30) | .k(1) | $_[0 - $.k]", "30\n"),
    ] {
        let (ok, out, err) = qua(&[q]);
        assert!(ok, "{q}: {err}");
        assert_eq!(out, answer, "{q}");
    }
}
