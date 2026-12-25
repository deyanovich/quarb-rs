//! The articles' review of 2026-11-26 (the second list of frictions
//! and defects): each test is one finding, held on the `qua`
//! program, with what it answered before in its comment.

use std::path::{Path, PathBuf};

fn dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-review1126-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// One run of `qua` in `dir`: its output on one line, what it said
/// beside it, whether it answered.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("QUARB_OFFLINE", "localhost")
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

/// The answer of a run that answers and says nothing beside it.
fn quiet(dir: &Path, args: &[&str]) -> String {
    let (out, err, ran) = qua(dir, args);
    assert!(ran, "{args:?}: {err}");
    assert_eq!(err, "", "{args:?}");
    out
}

/// A1. After a command of an `exec:` mount on the aggregation pipe
/// the answering threads stand nowhere, as after a built-in reducer.
/// (They stood on the first input thread's node: `::y` read the
/// first row's cell beside every line, `%(v = "1"; back = "2"; at =
/// /row)`.) The read of the thread's node there is null and told,
/// once for the read with the count of the threads (NOT_A_NODE; the
/// user's ruling of 2026-12-23, IM16: "agreed, warn"): it said
/// nothing until 0.80. The cursor asks nothing.
#[test]
fn no_place_after_a_mounted_command_on_the_aggregation_pipe() {
    if !Path::new("/usr/bin/sort").exists() {
        return;
    }
    let d = dir("a1");
    std::fs::write(d.join("pairs.csv"), "k,y\na,2\na,3\nb,9\n").unwrap();
    let told = |times: &str| {
        format!(
            "warning NOT_A_NODE (::y): '::y' was read {times} after a reduction, where the \
             thread stands on no node, and answered null; a reduction's result is a value and \
             has no place, and a query that reads a node after it names the node ('(^::y)' \
             reads the root). Spell it another way: qua man NOT_A_NODE"
        )
    };
    assert_eq!(
        qua(
            &d,
            &[
                "/row::y @| u:sort(-n) | %(v = $_; back = ::y; at = $$_)",
                "pairs.csv",
                "u=exec:/usr/bin",
            ],
        ),
        (
            r#"%(v = "2"; back = null; at = null) %(v = "3"; back = null; at = null) %(v = "9"; back = null; at = null)"#.to_string(),
            told("3 times"),
            true
        )
    );
    // as the built-in reducer leaves it
    assert_eq!(
        qua(
            &d,
            &[
                "/row::y @| count | %(n = $_; back = ::y; at = $$_)",
                "pairs.csv"
            ],
        ),
        (
            "%(n = 3; back = null; at = null)".to_string(),
            told("once"),
            true
        )
    );
}

/// A2. A step's own predicate reads the edge as the candidate
/// crossed it. (It read the potential's weight with the opposite
/// sign: `--trail[$-:weights[1] > 0_m]` kept the two descents, where
/// the filter after the step keeps the climb.)
#[test]
fn a_steps_predicate_reads_the_edge_as_it_is_crossed() {
    let d = dir("a2");
    let db = rusqlite::Connection::open(d.join("trails.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE huts (id INTEGER PRIMARY KEY, name TEXT NOT NULL,
           elevation INTEGER NOT NULL);
         INSERT INTO huts VALUES (1, 'Larch Hut', 1620), (2, 'Col Hut', 2310),
           (3, 'Lake Hut', 1980), (4, 'Glacier Hut', 2740);
         CREATE TABLE trails (id INTEGER PRIMARY KEY,
           a INTEGER NOT NULL REFERENCES huts(id),
           b INTEGER NOT NULL REFERENCES huts(id), hours REAL NOT NULL);
         INSERT INTO trails VALUES (1, 1, 2, 3.5), (2, 2, 3, 1.5), (3, 2, 4, 3.0);",
    )
    .unwrap();
    drop(db);
    std::fs::write(
        d.join("trails.model"),
        "ref /trails/*::a --> /huts/*[::id = $];\n\
         ref /trails/*::b --> /huts/*[::id = $];\n\
         edge /trails/*: ::a -- ::b as trail weights(::hours<_h>);\n\
         weight-potential /huts/*::elevation<_m>;\n",
    )
    .unwrap();
    let walk = |q: &str| quiet(&d, &["--model", "trails.model", q, "trails.db"]);
    let from = r#"/huts/*[::name = "Col Hut"]"#;
    let shown = "%(::name; climb = $-:weights[1])";
    // every trail from the col, either way
    assert_eq!(
        walk(&format!("{from}--trail | {shown}")),
        r#"%(name = "Lake Hut"; climb = -330_m) %(name = "Glacier Hut"; climb = 430_m) %(name = "Larch Hut"; climb = -690_m)"#
    );
    // the climbs: on the step as after it
    let up = r#"%(name = "Glacier Hut"; climb = 430_m)"#;
    assert_eq!(
        walk(&format!("{from}--trail @| [$-:weights[1] > 0_m] | {shown}")),
        up
    );
    assert_eq!(
        walk(&format!("{from}--trail[$-:weights[1] > 0_m] | {shown}")),
        up
    );
    // by the edge's stored direction, and against it
    assert_eq!(
        walk(&format!("{from}->trail[$-:weights[1] < 0_m] | {shown}")),
        r#"%(name = "Lake Hut"; climb = -330_m)"#
    );
    assert_eq!(
        walk(&format!("{from}<-trail[$-:weights[1] < 0_m] | {shown}")),
        r#"%(name = "Larch Hut"; climb = -690_m)"#
    );
    assert_eq!(
        walk(&format!("{from}<-trail[$-:weights[1] > 0_m] | {shown}")),
        ""
    );
}

/// A3. An unnamed push under a ranged quantifier runs the rounds a
/// named one runs: the value it pushed last is what a round may
/// change. (The loop compared the capsa's named view alone, so it
/// stopped one round past its minimum: `.($. * 2){1;5}` answered
/// `@(1; 2; 4)`.)
#[test]
fn an_unnamed_push_runs_the_rounds_of_a_named_one() {
    let d = dir("a3");
    let run = |q: &str| quiet(&d, &[q]);
    assert_eq!(run("= .(1) | .($. * 2){1;5} | @."), "@(1; 2; 4; 8; 16; 32)");
    assert_eq!(
        run("= .(1) | .($. * 2){1;5} | @."),
        run("= 1 | .x | .x($.x * 2){1;5} | @.")
    );
    assert_eq!(
        run("= .(1) | .($. * 2){;9} | @."),
        "@(1; 2; 4; 8; 16; 32; 64; 128; 256; 512)"
    );
    // a round that pushes what the last one pushed is the fixpoint
    assert_eq!(run("= .(1) | .($.){1;5} | @."), "@(1; 1; 1)");
    assert_eq!(
        run("= .(1) | .($.){1;5} | @."),
        run("= 1 | .x | .x($.x){1;5} | @.")
    );
    // the exact count, as it was
    assert_eq!(run("= .(1) | .($. * 2){5} | @."), "@(1; 2; 4; 8; 16; 32)");
}

/// A28. A push still moving at the quantifier bound is refused under
/// the bound's own code, with the door to its page, named or not.
/// (It carried the general REFUSED and no pointer, though the page
/// names the case.)
#[test]
fn a_push_still_moving_at_the_bound_is_the_bounds_refusal() {
    let d = dir("a28");
    for q in [
        "= 1 | .x | .x($.x + 1){1;} | $.x",
        "= .(1) | .($. * 2){1;} | @.",
    ] {
        let (out, err, ran) = qua(&d, &[q]);
        assert!(!ran, "{q} ran: {out}");
        assert_eq!(
            err,
            "error QUANTIFIER_BOUND (the loop): refused: the push is still moving at the \
             quantifier bound (32): 32 rounds ran and the last still changed the capsae; give \
             the loop a ceiling, '{1;n}', to stop there (a written ceiling stands above the \
             bound), or raise --quantifier-bound. Give a bound: qua man QUANTIFIER_BOUND",
            "{q}"
        );
    }
    // a ceiling within the bound, as the page's remedy has it, and
    // one above it: a written ceiling stands (ruling 2026-11-28)
    assert_eq!(quiet(&d, &["= 1 | .x | .x($.x + 1){1;20} | $.x"]), "21");
    assert_eq!(quiet(&d, &["= 1 | .x | .x($.x + 1){1;700} | $.x"]), "701");
}

/// The books of the review's scratch file.
fn books(tag: &str) -> PathBuf {
    let d = dir(tag);
    std::fs::write(
        d.join("lib.json"),
        r#"{"books": [{"title": "Anna Karenina", "pages": 474, "tags": ["a", "b"]},
                      {"title": "Resurrection", "pages": 249, "tags": ["a"]},
                      {"title": "Ivanhoe", "pages": 552, "tags": ["b", "c", "a"]}]}"#,
    )
    .unwrap();
    d
}

/// What a refused run said.
fn refused(dir: &Path, args: &[&str]) -> String {
    let (out, err, ran) = qua(dir, args);
    assert!(!ran, "{args:?} ran: {out}");
    err
}

/// A29. The frontier bound's remedy fits the quantifier: no ceiling
/// is offered to one that has a ceiling, nor to one whose floor
/// takes the walk past the round. (Under `{;6}` it said "give the
/// quantifier a ceiling, {;M}".)
#[test]
fn the_frontier_bounds_remedy_fits_the_quantifier() {
    let d = dir("a29");
    let db = rusqlite::Connection::open(d.join("trails.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE huts (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
         INSERT INTO huts VALUES (1, 'Larch Hut'), (2, 'Col Hut'), (3, 'Lake Hut'),
           (4, 'Glacier Hut');
         CREATE TABLE trails (id INTEGER PRIMARY KEY,
           a INTEGER NOT NULL REFERENCES huts(id),
           b INTEGER NOT NULL REFERENCES huts(id));
         INSERT INTO trails VALUES (1, 1, 2), (2, 2, 3), (3, 2, 4), (4, 1, 3), (5, 3, 4),
           (6, 1, 4);",
    )
    .unwrap();
    drop(db);
    std::fs::write(
        d.join("trails.model"),
        "ref /trails/*::a --> /huts/*[::id = $];\n\
         ref /trails/*::b --> /huts/*[::id = $];\n\
         edge /trails/*: ::a -- ::b as trail;\n",
    )
    .unwrap();
    let said = |quantifier: &str| {
        let q = format!(r#"/huts/*[::name = "Col Hut"](--trail){quantifier} @| count"#);
        refused(
            &d,
            &[
                "--model",
                "trails.model",
                "--frontier-bound",
                "1",
                &q,
                "trails.db",
            ],
        )
    };
    let head = "error FRONTIER_BOUND (round 2): refused: the frontier bound (1) is exceeded at \
                round 2: 6 expansion paths in flight over 3 nodes; ";
    let tail = ". Narrow first: qua man FRONTIER_BOUND";
    assert_eq!(
        said("{1;}"),
        format!("{head}give the quantifier a ceiling, {{;M}}, or raise --frontier-bound{tail}")
    );
    assert_eq!(
        said("{;4}"),
        format!(
            "{head}the quantifier's ceiling (4) is not under that round: stop before it \
             ('{{;1}}'), narrow the steps with a predicate, or raise --frontier-bound{tail}"
        )
    );
    for floor in ["{3;}", "{3}"] {
        assert_eq!(
            said(floor),
            format!(
                "{head}the quantifier's floor (3) takes the walk past that round: narrow the \
                 steps with a predicate, or raise --frontier-bound{tail}"
            ),
            "{floor}"
        );
    }
}

/// A30. The note of a JSON-path comparison that is not pushed whole
/// promises no prefilter: where one narrows the fetch its own line
/// says so. (It said "this shape rides the partial prefilter" of a
/// `!=` that sends none.)
#[test]
fn a_json_path_comparison_promises_no_prefilter() {
    let d = dir("a30");
    let db = rusqlite::Connection::open(d.join("shop.db")).unwrap();
    db.execute_batch(
        r#"CREATE TABLE orders (id INTEGER PRIMARY KEY, payload JSON);
           INSERT INTO orders VALUES (1, '{"warehouse":"W-03","total":120}'),
             (2, '{"warehouse":"W-01","total":200}'), (3, '{"warehouse":"W-02","total":90}');"#,
    )
    .unwrap();
    drop(db);
    let note = "info TYPE_NOT_PUSHED (query): a JSON-path comparison pushes whole only as \
                fixed-path string equality (a comparison with a number reads the other side \
                as a number, and no extractor does that); scanning";
    let (out, said, ran) = qua(
        &d,
        &[
            "--info",
            "/orders/*[/payload::warehouse != 'W-03'] @| count",
            "shop.db",
        ],
    );
    assert!(ran, "{said}");
    assert_eq!(out, "2");
    // (a comparison with a text is told without the number's reason,
    // which it was given too: the review of 2026-12-17, bridges-sql
    // B-M1)
    assert_eq!(
        said,
        "info TYPE_NOT_PUSHED (query): a JSON-path comparison pushes whole only as \
         fixed-path string equality, '=' against a text at a path of names; scanning"
    );
    let (out, said, ran) = qua(
        &d,
        &[
            "--info",
            "/orders/*[/payload::total > 150] @| count",
            "shop.db",
        ],
    );
    assert!(ran, "{said}");
    assert_eq!(out, "1");
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(lines.len(), 2, "{said}");
    assert_eq!(lines[0], note);
    assert!(
        lines[1].starts_with("info PUSHED (prefilter): partial pushdown: WHERE "),
        "{said}"
    );
}

/// A32. A lone read in brackets after the plain pipe, judged a
/// condition where its value is known, is told of as every other
/// condition there is. (It raised no CANONICAL_FORM, and the sweep
/// to `@| [cond]` goes by the info.)
#[test]
fn a_lone_read_as_a_condition_is_told_its_canonical_form() {
    let d = books("a32");
    let (out, said, ran) = qua(
        &d,
        &[
            "--info",
            "/books/* | .b(::title) | [$.b] @| count",
            "lib.json",
        ],
    );
    assert!(ran, "{said}");
    assert_eq!(out, "3");
    assert_eq!(
        said,
        "info CANONICAL_FORM (| [$.b]): '| [$.b]' filters the threads; the canonical form is \
         '@| [$.b]', beside '@| [n]' and '@| [a..b]'. Spell it another way: qua man \
         CANONICAL_FORM"
    );
}

/// B. Refusals that say what to write: each was a refusal that named
/// another construct, or none. The cure each names is run beside it.
#[test]
fn a_refusal_names_what_to_write() {
    let d = books("b");
    let lib = |q: &str| refused(&d, &[q, "lib.json"]);
    let answer = |q: &str| quiet(&d, &[q, "lib.json"]);
    // B1: a regula the threads did not share, in a body fed its
    // context whole
    assert!(
        lib(r#"/books/* | .big(::pages > 300) | .t(::title) @|{.big} %($.big; who = ($.t | join(", ")))"#)
            .contains(
                "does not hold it where '$.t' is read; every member's value is in the list \
                 '#.:t', and a reducer reads each member's by '--of=$.t'"
            )
    );
    assert_eq!(
        answer(
            r#"/books/* | .big(::pages > 300) | .t(::title) @|{.big} %($.big; who = (#.:t | join(", ")))"#
        ),
        r#"%(big = true; who = "Anna Karenina, Ivanhoe") %(big = false; who = "Resurrection")"#
    );
    // B3: the input written as the first operand, a read of the
    // node. The refusal named the spelling with the read before the
    // pipe; from 0.79 one operand more than the command takes is the
    // nested form (the count rule), and two more are refused with
    // the signature alone
    assert_eq!(answer("/books/* | substr(::title; 1..3)"), "Ann Res Iva");
    assert_eq!(answer("/books/* | ::title | substr(1..3)"), "Ann Res Iva");
    assert!(
        lib("/books/* | substr(::title; 1..3; 5)").contains(
            "'substr' takes 1 operand at most, 3 given; the signature: substr{text}(range)"
        )
    );
    // B4: a record's field in a push body
    assert!(
        refused(
            &d,
            &[r#"= %(label = "Anna Karenina") | .book(:label) | $.book"#]
        )
        .contains("a field of the record in hand is read from the topic, '$_:label'")
    );
    assert_eq!(
        quiet(
            &d,
            &[r#"= %(label = "Anna Karenina") | .book($_:label) | $.book"#]
        ),
        "Anna Karenina"
    );
    // B5: a correlation inside parentheses
    assert!(
        lib("^ | %(n = (^/books/* <=> /books/*[::title = $$0::title] @| count))").contains(
            "a correlation stands at the top of a query, not inside parentheses: write the \
             join as the stream, 'A <=> B[::x = $$0::x] @| count', or read the table it saved"
        )
    );
    // B6: a lone read that holds a number
    assert!(
        lib("/books/* | .b(::pages) | [$.b] @| count")
            .contains("a test that it is there is '@| [$.b != null]'")
    );
    assert_eq!(
        answer("/books/* | .b(::pages) @| [$.b != null] @| count"),
        "3"
    );
    // B7: a range that starts at a regula
    assert!(
        refused(&d, &["= 1800 | .y0 | $.y0..1803 @| count"]).contains(
            "a range that starts at a regula takes the read in parentheses, '($.y0)..1803'"
        )
    );
    assert_eq!(quiet(&d, &["= 1800 | .y0 | ($.y0)..1803 @| count"]), "4");
    // B8: a definition of a value
    let value = "a value is defined from a read and its pipe: 'def &kp: ::pages | $_ div 1000;'";
    for q in [
        "def &kp: (::pages div 1000); /books/* | %(::title; r = &kp)",
        "def &kp: ::pages div 1000; /books/* | %(::title; r = &kp)",
    ] {
        let said = lib(q);
        assert!(said.contains(value), "{q}: {said}");
        assert!(
            !said.contains("a pipeline fragment's body starts"),
            "{q}: {said}"
        );
    }
    assert_eq!(
        answer("def &kp: ::pages | $_ div 1000; /books/* | %(r = &kp)"),
        "%(r = 0.474) %(r = 0.249) %(r = 0.552)"
    );
    // ... and one that opens with a command's call. The refusal
    // offered the expression head, '= expr', and behind that sign
    // the body is read from the root: the root's title on every
    // book, in silence (lang's finding of 2026-11-28). It offers the
    // read and its pipe, which answers.
    let said = lib("def &t: upper(::title); /books/* | %(::title; t = &t)");
    assert!(
        said.contains(
            "in fragment '&t' body: 'upper(…)' is a command's call, a value written where a \
             path, a predicate or a pipeline stands; a value is defined from a read and its \
             pipe: 'def &t: ::title | upper;'"
        ),
        "{said}"
    );
    assert!(!said.contains("= expr"), "{said}");
    // no body of a definition is advised the expression head
    let said = lib("def &t: upper; /books/* | %(::title; t = &t)");
    assert!(
        said.contains("expected a navigation operator before 'upper' (a path starts with '/')"),
        "{said}"
    );
    assert!(!said.contains("= expr"), "{said}");
    // a query's own head still is
    assert!(lib("upper(::title)").contains("open with an expression head: '= expr'"));
    // B9: two options with a ';' between
    assert!(lib("^ | tree(--depth=2; --sample=3)").contains(
        "the options of 'tree' are separated by a space, as in the shell, and take no ';' \
             between them"
    ));
    // (an operand after the options is told as it was)
    assert!(lib("^ | tree(--depth=2; ::title)").contains("the options of 'tree' stand last"));
    // B10: a witness past the joined expressions, in the language's
    // own sigils
    assert!(
        lib("/books/* <=> /books/*[::title = $$0::title] | %($$1::title; $$2::pages)").contains(
            "the pipeline reads '$$2', and one expression is joined: '$$0' is the driver, \
             '$$1' its witness"
        )
    );
    assert!(
        lib("/books/* | %($$1::title)")
            .contains("the pipeline reads '$$1', and no expression is joined")
    );
    // B15: a slice glued to the capsa's list
    assert!(
        refused(&d, &["= 1 | .(2) | .(3) | @.[..2]"])
            .contains("'@.[' is no slice: the capsa's list is sliced in parentheses, '(@.)[..2]'")
    );
    assert_eq!(quiet(&d, &["= 1 | .(2) | .(3) | (@.)[..2]"]), "@(2; 3)");
    // B17: a push's body that opens with a push
    assert!(
        refused(&d, &["= 1 | .x | .x(.y(2) | $.x + $.y){2} | $.x"]).contains(
            "a push's body opens with a path or a value, and this one opens with a push of \
             its own, '.y(…)': a value the body needs is pushed before it, \
             '| .y(…) | .x(…)'"
        )
    );
    assert_eq!(
        quiet(&d, &["= 1 | .x | .y(2) | .x($.x + $.y){2} | $.x"]),
        "5"
    );
}

/// A5. Two instants read from data as texts: their difference is
/// the span, as it is when one of them is written in the query; an
/// instant's text takes a span's text. (`$.a - $.b` over two
/// timestamps was null, and a table of `min`, `median`, `max` over
/// such differences three nulls.) A sum of two instants' texts
/// keeps the null it had.
#[test]
fn two_instant_texts_give_their_span() {
    let d = dir("a5");
    let run = |q: &str| quiet(&d, &[q]);
    let span = "4d 9h 40min 45s";
    assert_eq!(
        run(r#"= "2016-07-29T09:40:45Z" | .a | "2016-07-25T00:00:00Z" | .b | $.a - $.b"#),
        span
    );
    assert_eq!(
        run(r#"= "2016-07-29T09:40:45Z" | .a | $.a - "2016-07-25T00:00:00Z""#),
        span
    );
    assert_eq!(
        run(
            r#"= "2016-07-29T09:40:45Z" | .a | "2h" | .b | %(minus = $.a - $.b; plus = $.a + $.b; back = $.b + $.a)"#
        ),
        "%(minus = 2016-07-29T07:40:45Z; plus = 2016-07-29T11:40:45Z; back = \
         2016-07-29T11:40:45Z)"
    );
    assert_eq!(
        run(r#"= "2016-07-29" | .a | "2016-07-25" | .b | $.a + $.b"#),
        "null"
    );
    // numbers as texts are numbers, as they were
    assert_eq!(run(r#"= "5" | .a | "3" | .b | $.a - $.b"#), "2");
}

/// A6. An instant less a quantity that is no span is refused, as an
/// instant less a bare number is. (`now() - 5_m` and `now() - 2_wk`
/// were null: in a predicate, an empty answer and status 0.) An
/// operand with no reading keeps the null that propagates.
#[test]
fn an_instant_less_a_quantity_that_is_no_span_is_refused() {
    let d = dir("a6");
    let now = |q: &str| qua(&d, &["--now", "2026-07-31T12:00:00Z", q]);
    for (q, what) in [
        ("= now() - 5_m", "a quantity that is no span (5_m)"),
        ("= now() - 2_wk", "a quantity that is no span (2_wk)"),
        ("= now() - 3", "a number"),
    ] {
        let (out, err, ran) = now(q);
        assert!(!ran, "{q} ran: {out}");
        assert_eq!(
            err,
            format!(
                "error REFUSED (query): refused: the difference is not defined for an instant \
                 and {what}: an instant takes a span by '+'/'-' and gives a span by '-' from an \
                 instant"
            ),
            "{q}"
        );
    }
    assert_eq!(now("= now() - 2_week").0, "2026-07-17T12:00:00Z");
    assert_eq!(
        now("= now() - null"),
        ("null".to_string(), String::new(), true)
    );
    assert_eq!(
        now(r#"= now() - "x""#),
        ("null".to_string(), String::new(), true)
    );
}

/// A7. After the aggregation pipe a thread that stands on a node
/// reaches a mounted text program as the node's text (spec:
/// Environments, "a node as its text"). (It reached it as an empty
/// line: `/books/*/title @| u:wc(-lc)` counted the newlines and no
/// title.)
#[test]
fn a_node_reaches_a_text_program_as_its_text() {
    if !Path::new("/usr/bin/wc").exists() {
        return;
    }
    let d = books("a7");
    let wc = |q: &str| quiet(&d, &[q, "lib.json", "u=exec:/usr/bin"]);
    assert_eq!(
        wc("/books/*/title @| u:wc(-lc)"),
        wc("/books/*::title @| u:wc(-lc)")
    );
    let counted: Vec<String> = wc("/books/*/title @| u:wc(-lc)")
        .split_whitespace()
        .map(str::to_string)
        .collect();
    assert_eq!(counted, ["3", "35"]);
    // after the plain pipe too, once a thread (the user's ruling of
    // 2026-11-28: "plain pipe and aggregation pipe should agree"; a
    // bare node fed nothing there, and the counts were 0 0 0)
    assert_eq!(wc("/books/*/title | u:wc(-c)"), "14 13 8");
    assert_eq!(wc("/books/*/title | :: | u:wc(-c)"), "14 13 8");
    // a node whose own text is empty hands the empty text
    assert_eq!(wc("/books/* | u:wc(-c)"), "0 0 0");
    // and on the stream it is still a line, the last one too: one
    // line a thread. (The lines were joined and the last, being
    // empty, had no end: three threads came back as two.)
    assert_eq!(wc("/books/* @| u:cat @| count"), "3");
    assert_eq!(wc("/books/*[1] @| u:cat @| count"), "1");
    assert_eq!(wc("/books/* @| u:wc(-l)"), "3");
}

/// A15. A macro's recall of a regula its template does not bind
/// reads the invoking query's regula (spec: Hygiene, "a binder born
/// in the macro's own template" is what is renamed). (Every template
/// name was renamed, the recall among them, into a name nothing
/// pushes: "no push '.n·1' in the query".) A binder the template
/// does make stays fresh, and the caller's regula of that name is
/// not touched.
#[test]
fn a_macros_recall_of_the_callers_regula_reads_it() {
    let d = books("a15");
    assert_eq!(
        quiet(
            &d,
            &[
                r#"macro &rate($w): q(((/tags/*[:: = $w] @| count) * 1000 div $.n | round(2))); /books/* | .n(::pages) | %(::title; r = &rate("c"))"#,
                "lib.json",
            ],
        ),
        r#"%(title = "Anna Karenina"; r = 0.0) %(title = "Resurrection"; r = 0.0) %(title = "Ivanhoe"; r = 1.81)"#
    );
    let own = "macro &m($x): q(.t(1) | $.t + $.n + $x); = 5 | .n | &m(0)";
    assert_eq!(quiet(&d, &[own]), "6");
    assert_eq!(
        quiet(&d, &["--expand", own]),
        "= 5 | .n | .t·1(1) | $.t·1 + $.n + 0"
    );
    // the template's own binder of the caller's name: fresh, and the
    // caller's regula after it is the caller's
    let shadow = "macro &m($x): q(.n(1) | $.n + $x); = 5 | .n | &m(0)";
    assert_eq!(quiet(&d, &[shadow]), "1");
    assert_eq!(
        quiet(&d, &["--expand", shadow]),
        "= 5 | .n | .n·1(1) | $.n·1 + 0"
    );
    assert_eq!(quiet(&d, &[&format!("{shadow} | $.n")]), "5");
    // a name nobody pushes is told under the name as written
    let said = refused(
        &d,
        &["macro &m($x): q(.t(1) | $.t + $.nosuch + $x); = 5 | .n | &m(0)"],
    );
    assert!(said.contains("no push '.nosuch' in the query"), "{said}");
}

/// A17. A program a mounted directory does not have is refused
/// before anything runs, as an alias that is not mounted is. (It was
/// refused when its command was reached: `| u:touch(f) |
/// u:nosuchprogram` left the file behind, and the refusal had two
/// heads, "refused: not yet supported: …". It then said "not yet
/// supported" of a program that is not there; since the ruling of
/// 2026-12-01 it is a refusal, under REFUSED.)
#[test]
fn a_program_the_mount_lacks_is_refused_before_the_run() {
    if !Path::new("/usr/bin/touch").exists() {
        return;
    }
    let d = dir("a17");
    let (out, err, ran) = qua(
        &d,
        &[
            r#"= "x" | u:touch("ran.flag") | u:nosuchprogram"#,
            "u=exec:/usr/bin",
        ],
    );
    assert!(!ran, "{out}");
    assert_eq!(
        err,
        "error REFUSED (query): refused: environment 'u' has no command 'nosuchprogram' \
         (exec:/usr/bin)"
    );
    assert!(!d.join("ran.flag").exists(), "the command before it ran");
    // the program that is there runs
    assert_eq!(quiet(&d, &[r#"= "x" | u:cat"#, "u=exec:/usr/bin"]), "x");
}

/// A10. An operand's path takes the bare resolution arrow mid-path,
/// as a branch's walk does. (`(//ref--> @| count)` was "expected ')'
/// to close a group", where the same path stood at the top of a
/// query and in a push's body: "what it cites" could not stand in a
/// record beside "what it links".)
#[test]
fn an_operands_path_takes_the_bare_resolution_arrow() {
    let d = dir("a10");
    std::fs::write(
        d.join("refs.md"),
        "# The fence\n\nTom whitewashes the fence.\n\n# Ben Rogers\n\n\
         Ben arrives. See [the fence](#the-fence).\n",
    )
    .unwrap();
    let text = |q: &str| quiet(&d, &[q, "text:refs.md"]);
    assert_eq!(text("^ | .n(//ref--> @| count) | $.n"), "1");
    assert_eq!(text("^ | (//ref--> @| count)"), "1");
    assert_eq!(
        text("^ | %(n = (//ref--> @| count); l = (//ref @| count))"),
        "%(n = 1; l = 1)"
    );
    // the arrow that opens an operand's path, as it was
    assert_eq!(
        text("//ref | %(to = (-->::lemma))"),
        r#"%(to = "The fence")"#
    );
}

/// Refusals of the review's first batch that did not say what to
/// write (the lang session's list of 2026-11-26).
#[test]
fn more_refusals_name_what_to_write() {
    let d = books("more");
    let lib = |q: &str| refused(&d, &[q, "lib.json"]);
    // a scalar command's call form after a pipe: one operand more
    // than it takes, the first of them its input. The refusal named
    // both spellings; from 0.79 the call is read so (the count rule)
    assert_eq!(quiet(&d, &["= 1 | abs(3 - 5)"]), "2");
    assert_eq!(quiet(&d, &["= 3 - 5 | abs"]), "2");
    assert_eq!(quiet(&d, &["= (abs(3 - 5))"]), "2");
    assert_eq!(
        refused(&d, &["= 1 | abs(3 - 5; 2)"]),
        "error SYNTAX (query): parse error: 'abs' takes no operand, 2 given; the signature: \
         abs{number}() (at character 19)"
    );
    // a macro with no parameter
    assert!(refused(&d, &["macro &gen(): q(= 1); &gen()"]).contains(
        "a macro with no parameter is written without the parentheses, 'macro &gen: …;', \
             and invoked so, '&gen'"
    ));
    // a mark glued to a wildcard is the name pattern
    assert!(
        lib(r#"/books/*.c | /tags/*[:: = "a"] | $$.c::title"#).contains(
            "no push '.c' in the query; nothing is pushed; '*.c' on a step is a name pattern: \
             a mark stands apart from its step, '* .c'"
        )
    );
    assert_eq!(
        quiet(
            &d,
            &[
                r#"/books/* .c | /tags/*[:: = "c"] | $$.c::title"#,
                "lib.json"
            ]
        ),
        "Ivanhoe"
    );
    // `| top` after the plain pipe no longer names the window, which
    // 0.75 deprecates
    assert_eq!(
        lib("/books/* | top(1; ::pages)"),
        "error REFUSED (query): refused: 'top' ranks a context: write '@| top(…)'; on the \
         plain pipe it ranks the rows of a table or the items of a list"
    );
}

/// A24. A key the root of a grafted cell lacks is told of as the
/// grafted document's nodes are: the misspelled key was told on a
/// column and one level down inside the cell, and was silent at the
/// cell itself.
#[test]
fn a_key_a_grafted_cell_lacks_is_told_of() {
    let d = dir("a24");
    let db = rusqlite::Connection::open(d.join("shop.db")).unwrap();
    db.execute_batch(
        r#"CREATE TABLE orders (id INTEGER PRIMARY KEY, status TEXT, payload JSON);
           INSERT INTO orders VALUES
             (1, 'open', '{"city":"Lyon","geo":{"country":"FR"}}'),
             (2, 'done', '{"city":"Nice","geo":{"country":"FR"}}');"#,
    )
    .unwrap();
    drop(db);
    let told = |q: &str| {
        let (out, err, ran) = qua(&d, &[q, "shop.db"]);
        assert!(ran, "{q}: {err}");
        (out, err)
    };
    assert_eq!(
        told("/orders/1/payload::citty"),
        (
            "null".to_string(),
            "warning UNKNOWN_PROPERTY (::citty): the one node read has no property 'citty'; \
             its properties: city. Spell it another way: qua man UNKNOWN_PROPERTY"
                .to_string()
        )
    );
    assert_eq!(
        told("/orders/*/payload::citty").1,
        "warning UNKNOWN_PROPERTY (::citty): none of the 2 nodes read has the property \
         'citty'; their properties: city. Spell it another way: qua man UNKNOWN_PROPERTY"
    );
    // the key that is there is read in silence, and a column is told
    // of by the table as it was
    assert_eq!(
        told("/orders/*/payload::city"),
        ("Lyon Nice".to_string(), String::new())
    );
    assert_eq!(
        told("/orders/*::statuss @| count").1,
        "warning UNKNOWN_PROPERTY (/orders): no property 'statuss' on /orders; its \
         properties: id, status, payload. Spell it another way: qua man UNKNOWN_PROPERTY"
    );
}

/// A24, the other half. A condition on a key no row has is told of
/// where the database could answer it too: the door is asked for a
/// row with the key before a plan that tests it runs, and where there
/// is none the engine reads the rows and tells the name. (The
/// statement answered nothing and said nothing, and so did the scan
/// behind a prefilter that kept the rows with the key; `--no-pushdown`
/// told of the name.)
#[test]
fn a_key_no_row_has_is_told_of_where_the_database_could_answer() {
    let d = dir("a24p");
    let db = rusqlite::Connection::open(d.join("shop.db")).unwrap();
    db.execute_batch(
        r#"CREATE TABLE orders (id INTEGER PRIMARY KEY, status TEXT, payload JSON);
           INSERT INTO orders VALUES
             (1, 'open', '{"city":"Lyon","geo":{"country":"FR"}}'),
             (2, 'done', '{"city":"Nice","geo":{"country":"FR"},"promo":"spring"}'),
             (3, 'done', NULL);"#,
    )
    .unwrap();
    drop(db);
    let told = |args: &[&str]| {
        let (out, err, ran) = qua(&d, args);
        assert!(ran, "{args:?}: {err}");
        (out, err)
    };
    let nowhere = "warning UNKNOWN_PROPERTY (::citty): none of the 2 nodes read has the property \
                   'citty'; their properties: city, promo. Spell it another way: qua man \
                   UNKNOWN_PROPERTY";
    // a comparison the database answers whole, a count over it, and
    // the truth test whose prefilter keeps the rows with the key
    for (q, answer) in [
        (r#"/orders/*[/payload::citty = "Lyon"]::id"#, ""),
        (r#"/orders/*[/payload::citty = "Lyon"] @| count"#, "0"),
        ("/orders/*[/payload::citty]::id", ""),
    ] {
        assert_eq!(
            told(&[q, "shop.db"]),
            (answer.to_string(), nowhere.to_string()),
            "{q}"
        );
        // and as the run with nothing pushed tells it
        assert_eq!(
            told(&["--no-pushdown", q, "shop.db"]),
            (answer.to_string(), nowhere.to_string()),
            "{q}"
        );
    }
    // the planner's account says why the statement was not sent
    let (_, said) = told(&[
        "--info",
        r#"/orders/*[/payload::citty = "Lyon"]::id"#,
        "shop.db",
    ]);
    assert!(
        said.contains(
            "info CONDITION_NOT_PUSHED (query): no row the plan would read has the key 'citty' \
             under /payload, and a name that is nowhere is the run's to tell: the conditions on \
             JSON stay with the engine; scanning"
        ),
        "{said}"
    );
    // a key one level down
    assert_eq!(
        told(&[r#"/orders/*[/payload/geo::countri = "FR"]::id"#, "shop.db"]),
        (
            String::new(),
            "warning UNKNOWN_PROPERTY (::countri): none of the 2 nodes read has the property \
             'countri'; their properties: country. Spell it another way: qua man \
             UNKNOWN_PROPERTY"
                .to_string()
        )
    );
    // a key that is there is the database's to answer, in silence
    let (out, said) = told(&[
        "--info",
        r#"/orders/*[/payload::city = "Lyon"]::id"#,
        "shop.db",
    ]);
    assert_eq!(out, "1");
    assert!(
        said.contains("info PUSHED (query): pushdown: SELECT orders.id FROM orders WHERE")
            && !said.contains("UNKNOWN_PROPERTY"),
        "{said}"
    );
    // the rows that count are the plan's: a key that only a row the
    // other condition drops has is in no node read, and the other
    // condition still goes ahead of the scan
    let (out, said) = told(&[
        "--info",
        r#"/orders/*[::status = "open"][/payload::promo = "spring"]::id"#,
        "shop.db",
    ]);
    assert_eq!(out, "");
    assert!(
        said.contains("no row the plan would read has the key 'promo' under /payload")
            && said.contains("partial pushdown: WHERE orders.status = 'open' on orders")
            && said.contains(
                "warning UNKNOWN_PROPERTY (::promo): the one node read has no property 'promo'; \
                 its properties: city."
            ),
        "{said}"
    );
    assert_eq!(
        told(&[
            r#"/orders/*[::status = "done"][/payload::promo = "spring"]::id"#,
            "shop.db"
        ]),
        ("2".to_string(), String::new())
    );
    // where no row has the node the key is read on, nothing is read
    // on either road and the statement runs
    let (out, said) = told(&[
        "--info",
        r#"/orders/*[/payload/geoo::country = "FR"]::id"#,
        "shop.db",
    ]);
    assert_eq!(out, "");
    assert!(
        said.contains("info PUSHED (query): pushdown:") && !said.contains("UNKNOWN_PROPERTY"),
        "{said}"
    );
}

/// Three more refusals that say what to write (the review's B2, B11,
/// B12).
#[test]
fn three_more_refusals_name_what_to_write() {
    let d = books("b2");
    let lib = |q: &str| refused(&d, &[q, "lib.json"]);
    // B2: a push with a body between two plain steps
    assert!(
        lib(r#"/books/* .book(::title) /tags/*[$.book *= "v"]::"#).contains(
            "'.book(…)' between two steps is no push: a push with a body stands after a pipe, \
             '| .book(…) | /step', and between steps a mark names the node, \
             '/a/* .B /b/*[$$.B::x = …]'"
        )
    );
    assert_eq!(
        quiet(
            &d,
            &[r#"/books/* .B /tags/*[$$.B::title *= "v"]::"#, "lib.json"]
        ),
        "b c a"
    );
    // a mark and a group of steps after it, as it was
    assert_eq!(
        quiet(&d, &["/books/*[1] .B (/tags/*)+ | ::", "lib.json"]),
        "a b"
    );
    // B11: a command's bare word indexed among a call's operands
    assert!(
        refused(
            &d,
            &[r#"= "   12 the" | .total(40) | %(share = round(words[1] div $.total; 4))"#]
        )
        .contains(
            "'words[' indexes the text \"words\": among a call's operands a bare word is \
             text. Where 'words' is the command, the expression stands before the call and is \
             piped into it, '(words[1] … | call(…))'"
        )
    );
    assert_eq!(
        quiet(
            &d,
            &[r#"= "   12 the" | .total(40) | %(share = (words[1] div $.total | round(4)))"#]
        ),
        "%(share = 0.3)"
    );
    // B12: a graph command's operand of two steps
    let g = dir("b12");
    let db = rusqlite::Connection::open(g.join("net.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE stations (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
         INSERT INTO stations VALUES (1, 'A'), (2, 'B');
         CREATE TABLE roads (id INTEGER PRIMARY KEY,
           \"from\" INTEGER NOT NULL REFERENCES stations(id),
           \"to\" INTEGER NOT NULL REFERENCES stations(id));
         INSERT INTO roads VALUES (1, 1, 2);",
    )
    .unwrap();
    drop(db);
    let said = refused(
        &g,
        &[
            "/stations/* @| graph:distance(<-from->to; --from=/stations/1)",
            "net.db",
        ],
    );
    assert!(
        said.contains(
            "graph:distance takes one collecting step (->link, --road, ->*, ~*), and this \
             operand walks 2: rows that join two nodes are made one edge in a model, \
             'edge /roads/*: ::from -- ::to as road;', and the command then takes '--road'"
        ),
        "{said}"
    );
}

/// A8, A9. A symbolic link is priced at what it names, and a budget
/// is held against what the priced steps read at least. (A directory
/// of links was priced at nothing and passed any budget; a path
/// whose second step has no estimate passed a plain budget in
/// silence, whatever its first step read.)
#[cfg(unix)]
#[test]
fn a_budget_holds_a_link_and_a_path_with_an_unpriced_step() {
    let d = dir("a8");
    std::fs::create_dir_all(d.join("fs")).unwrap();
    std::fs::create_dir_all(d.join("links")).unwrap();
    // 38 bytes
    std::fs::write(
        d.join("fs/iliad.txt"),
        "Sing, O goddess, the anger of Achilles",
    )
    .unwrap();
    std::os::unix::fs::symlink("../fs/iliad.txt", d.join("links/iliad.txt")).unwrap();
    let over = "error REFUSED (query): refused: the plan reaches at least 38 bytes; the budget \
                allows 10";
    for target in ["text:fs", "text:links"] {
        assert_eq!(
            refused(
                &d,
                &["--budget", "bytes=10", "//paragraph @| count", target]
            ),
            over,
            "{target}"
        );
        assert_eq!(
            quiet(
                &d,
                &["--budget", "bytes=100", "//paragraph @| count", target]
            ),
            "1",
            "{target}"
        );
    }
    // a path whose second step no estimator prices: the first step's
    // bytes are a floor
    let words = "//paragraph//token<word> @| count";
    assert_eq!(
        refused(&d, &["--budget", "bytes=10", words, "corpus:fs"]),
        over
    );
    assert_eq!(
        quiet(&d, &["--budget", "bytes=100", words, "corpus:fs"]),
        "7"
    );
}

/// A quarq whose body opens with a fold parses, as one that opens
/// with the aggregation pipe does. (The head was read as one
/// command: "expected a command name after '|'".)
#[test]
fn a_quarqs_body_may_open_with_a_fold() {
    let d = books("fold");
    assert_eq!(
        quiet(
            &d,
            &[
                "/books/* | .k(::pages > 300) | .f(q(@|{.k} count)) @| [1] | $.f",
                "lib.json"
            ]
        ),
        "q(@|{.k} count)"
    );
}

/// D6. A line of verse is cited by the marker that governs it: a
/// verse marker inside a poetry block cites from its own line on.
/// (The marks of every line were filed on the verse block, each
/// with the offset it had in its own line, so every line of the
/// block was cited by the block's last marker: the lines of Mark
/// 1:2 were `mrk.1.3`, and 15 words of verse 2 were counted under
/// verse 3.)
#[test]
fn a_line_of_verse_is_cited_by_the_marker_that_governs_it() {
    let d = dir("d6");
    std::fs::write(
        d.join("mark.usfm"),
        "\\id MRK\n\\c 1\n\\p\n\\v 1 The beginning of the Good News.\n\\p\n\
         \\v 2 As it is written in the prophets,\n\
         \\q1 Behold, I send my messenger before your face,\n\
         \\q2 who will prepare your way before you:\n\\q1\n\
         \\v 3 the voice of one crying in the wilderness,\n\
         \\q2 Make ready the way of the Lord!\n\\p\n\\v 4 John came baptizing.\n",
    )
    .unwrap();
    let lit = |q: &str| quiet(&d, &[q, "lit:mark.usfm?scheme=web"]);
    assert_eq!(
        lit("//line | %(::taxis; ::milestone)"),
        r#"%(taxis = 1; milestone = "mrk.1.2") %(taxis = 2; milestone = "mrk.1.2") %(taxis = 3; milestone = "mrk.1.3") %(taxis = 4; milestone = "mrk.1.3")"#
    );
    // the words of each verse: seven of prose and two lines for the
    // second, two lines for the third
    assert_eq!(
        lit(r#"//token<word>[::milestone = "mrk.1.2"] @| count"#),
        "22"
    );
    assert_eq!(
        lit(r#"//token<word>[::milestone = "mrk.1.3"] @| count"#),
        "15"
    );
    // the marker is its line's: it stands outside the tree (ruling
    // 2026-11-27) and leads to the line's first word
    assert_eq!(lit("//milestone @| count"), "0");
    assert_eq!(
        lit(r#"*//web/mrk.1.3->milestone | %(w = ::; at = :path)"#),
        r#"%(w = "the"; at = "/poetry/stanza/line[3]/sentence/token[1]")"#
    );
    assert_eq!(
        lit("//line//token[<-milestone] | %(w = ::; v = (<-milestone::value))"),
        r#"%(w = "the"; v = "mrk.1.3")"#
    );
    // prose is read as it was
    assert_eq!(
        lit("//paragraph | ::milestone"),
        "null mrk.1.1 mrk.1.2 mrk.1.4"
    );
}

/// The jq bridge: a path's truth and its negation answer as jq does
/// on every kind of value (the articles' review, 02 X3: a test of a
/// boolean field could not be brought across, `(.payload.ok | not)`
/// in a group was "jq syntax error", and at the top of `select` an
/// untranslated construct). The truth test was written `(P:: != null
/// && P:: != false)`, which dropped a field holding `[]` or `{}`:
/// both are truthy to jq. Each expectation is what `jq` 1.8 prints
/// over these twelve events.
#[test]
fn the_jq_bridge_negates_a_condition_as_jq_does() {
    let d = dir("jq");
    std::fs::write(
        d.join("ev.json"),
        r#"{"events": [
 {"id": 1, "kind": "deploy", "payload": {"ok": true}},
 {"id": 2, "kind": "deploy", "payload": {"ok": false}},
 {"id": 3, "kind": "deploy", "payload": {"ok": null}},
 {"id": 4, "kind": "deploy", "payload": {}},
 {"id": 5, "kind": "deploy", "payload": {"ok": 0}},
 {"id": 6, "kind": "deploy", "payload": {"ok": ""}},
 {"id": 7, "kind": "deploy", "payload": {"ok": []}},
 {"id": 8, "kind": "deploy", "payload": {"ok": {}}},
 {"id": 9, "kind": "deploy"},
 {"id": 10, "kind": "build", "payload": {"ok": false}},
 {"id": 11, "kind": "deploy", "payload": {"ok": "no"}},
 {"id": 12, "kind": "deploy", "payload": {"ok": 1.5}}
]}"#,
    )
    .unwrap();
    for (filter, ids) in [
        (".events[] | select(.payload.ok) | .id", "1 5 6 7 8 11 12"),
        (".events[] | select(.payload.ok | not) | .id", "2 3 4 9 10"),
        (
            r#".events[] | select(.kind=="deploy" and (.payload.ok|not)) | .id"#,
            "2 3 4 9",
        ),
        (
            ".events[] | select((.payload.ok | not) | not) | .id",
            "1 5 6 7 8 11 12",
        ),
        (
            ".events[] | select(.payload.ok | not | not) | .id",
            "1 5 6 7 8 11 12",
        ),
        (
            r#".events[] | select(.kind == "build" or (.payload.ok | not)) | .id"#,
            "2 3 4 9 10",
        ),
        (
            r#".events[] | select((.kind == "deploy" and .payload.ok) | not) | .id"#,
            "2 3 4 9 10",
        ),
        (
            ".events[] | select(((.payload.ok | not) | not) | not) | .id",
            "2 3 4 9 10",
        ),
        (".events[] | select(.payload | not) | .id", "9"),
        (".events[] | select((.id > 6) | not) | .id", "1 2 3 4 5 6"),
        // a comparison with the literal true or false: the node is
        // a boolean and holds it (it was refused, "the literal true
        // alone in a condition")
        (".events[] | select(.payload.ok == false) | .id", "2 10"),
        (".events[] | select(.payload.ok == true) | .id", "1"),
        (
            ".events[] | select(.payload.ok != true) | .id",
            "2 3 4 5 6 7 8 9 10 11 12",
        ),
        (
            ".events[] | select(.payload.ok != false) | .id",
            "1 3 4 5 6 7 8 9 11 12",
        ),
        (".events[] | select(true == .payload.ok) | .id", "1"),
        (
            r#".events[] | select(.kind == "deploy" and .payload.ok != true) | .id"#,
            "2 3 4 5 6 7 8 9 11 12",
        ),
    ] {
        let (out, err, ran) = qua(&d, &["--jq", filter, "ev.json"]);
        assert!(ran, "{filter}: {err}");
        assert_eq!(out, ids, "{filter}");
    }
    // any other pipe inside a condition is refused by name, as it was
    let said = refused(
        &d,
        &[
            "--jq",
            ".events[] | select(.payload.ok | length) | .id",
            "ev.json",
        ],
    );
    assert!(
        said.contains("CONSTRUCT_NOT_TRANSLATED")
            && said.contains("a pipe inside select's condition"),
        "{said}"
    );
    // the literal alone, and an order against it, are refused by name
    for (filter, why) in [
        (
            ".events[] | select(true) | .id",
            "the literal true alone in a condition",
        ),
        (
            ".events[] | select(.payload.ok < true) | .id",
            "an order comparison with the literal true",
        ),
    ] {
        let said = refused(&d, &["--jq", filter, "ev.json"]);
        assert!(
            said.contains("FUNCTION_NOT_TRANSLATED") && said.contains(why),
            "{filter}: {said}"
        );
    }
}

/// The jq bridge and the kinds of JSON (the sitting's item 1, the
/// user's ruling of 2026-11-26: "take your recommendation"). Eight
/// events whose `v` is 3, "3", null, true, [3], {"n": 3}, "abc" and
/// absent; lang's table.
///
/// A comparison with `null` is translated exactly, by the node's
/// kind, and nothing is said: the ids are what `jq` 1.8.2 prints.
/// (It was written by the value, which is null for an array and an
/// object too: `.v == null` answered 3 5 6 8 and `.v != null` 1 2 4
/// 7.)
///
/// A comparison of a read with any other literal is told in a note,
/// once a query: the fifth tolerated difference. jq tells the kinds
/// apart and ranks them; the translation compares the values. The
/// ids beside each are jq's. Its "or null" half, below a literal, is
/// by the kind as well. Two keys compared tell the same note.
#[test]
fn the_jq_bridge_tells_null_by_the_nodes_kind() {
    let d = dir("jq-kinds");
    std::fs::write(
        d.join("kinds.json"),
        r#"{"events": [
 {"id": 1, "v": 3},
 {"id": 2, "v": "3"},
 {"id": 3, "v": null},
 {"id": 4, "v": true},
 {"id": 5, "v": [3]},
 {"id": 6, "v": {"n": 3}},
 {"id": 7, "v": "abc"},
 {"id": 8}
]}"#,
    )
    .unwrap();
    const NOTE: &str = "note: comparison: jq tells the kinds of JSON apart";
    let run = |cond: &str| {
        let filter = format!(".events[] | select({cond}) | .id");
        let (out, err, ran) = qua(&d, &["--jq", &filter, "kinds.json"]);
        assert!(ran, "{filter}: {err}");
        (out, err.matches(NOTE).count())
    };
    for (cond, ids) in [
        (".v == null", "3 8"),
        (".v != null", "1 2 4 5 6 7"),
        (".v <= null", "3 8"),
        (".v > null", "1 2 4 5 6 7"),
        (".v < null", ""),
        (".v >= null", "1 2 3 4 5 6 7 8"),
        ("null == .v", "3 8"),
        ("null != .v", "1 2 4 5 6 7"),
        ("null < .v", "1 2 4 5 6 7"),
        ("null >= .v", "3 8"),
        ("(.v == null) | not", "1 2 4 5 6 7"),
    ] {
        assert_eq!(run(cond), (ids.to_string(), 0), "{cond}");
    }
    for (cond, ids) in [
        (".v == 3", "1 2"),         // jq: 1
        (".v != 3", "3 4 5 6 7 8"), // jq: 2 3 4 5 6 7 8
        (r#".v == "3""#, "1 2"),    // jq: 2
        (".v > 2", "1 2"),          // jq: 1 2 5 6 7
        (".v >= 3", "1 2"),         // jq: 1 2 5 6 7
        // below a value is null too, and that half is by the kind:
        // the array and the object are not below (they were kept)
        (r#".v < "b""#, "2 3 7 8"),         // jq: 1 2 3 4 7 8
        (".v <= 3", "1 2 3 8"),             // jq: 1 3 4 8
        ("(.v == 3) | not", "3 4 5 6 7 8"), // jq: 2 3 4 5 6 7 8
        // told once, however many comparisons
        (".v > 2 and .v < 4", "1 2"),           // jq: 1
        (r#".v == 3 or .v == "abc""#, "1 2 7"), // jq: 1 7
        // beside an exact one, which agrees
        (".id > 2 and .v == null", "3 8"),
        (".v != null and .id < 6", "1 2 4 5"),
    ] {
        assert_eq!(run(cond), (ids.to_string(), 1), "{cond}");
    }
    // the candidate's own value against null is its kind (it was
    // refused): the null, and the six that are none, the array and
    // the object among them
    for (filter, values) in [
        (".events[].v | select(. == null)", "null"),
        (".events[].v | select(. != null)", "3 3 true null null abc"),
    ] {
        let (out, err, ran) = qua(&d, &["--jq", filter, "kinds.json"]);
        assert!(ran, "{filter}: {err}");
        assert_eq!(
            (out.as_str(), err.matches(NOTE).count()),
            (values, 0),
            "{filter}"
        );
    }
    // Two keys compared (the user's ruling of 2026-11-26, "agreed,
    // 1": the fifth difference reaches a key compared with another
    // key): translated as they were, each side's value read and a
    // container's null, and told the same note. Seven pairs: [1] and
    // [2]; [1] and [1]; {"n": 1} and null; 3 and "3"; 3 and 3; 2 and
    // 5; "pear" and "plum". The ids beside each are jq's.
    std::fs::write(
        d.join("pairs.json"),
        r#"{"events": [
 {"id": 1, "a": [1], "b": [2]},
 {"id": 2, "a": [1], "b": [1]},
 {"id": 3, "a": {"n": 1}, "b": null},
 {"id": 4, "a": 3, "b": "3"},
 {"id": 5, "a": 3, "b": 3},
 {"id": 6, "a": 2, "b": 5},
 {"id": 7, "a": "pear", "b": "plum"}
]}"#,
    )
    .unwrap();
    for (cond, ids) in [
        (".a == .b", "1 2 3 4 5"), // jq: 2 5
        (".a != .b", "6 7"),       // jq: 1 3 4 6 7
        (".a < .b", "6 7"),        // jq: 1 4 6 7
        (".a >= .b", "1 2 3 4 5"), // jq: 2 3 5
    ] {
        let filter = format!(".events[] | select({cond}) | .id");
        let (out, err, ran) = qua(&d, &["--jq", &filter, "pairs.json"]);
        assert!(ran, "{filter}: {err}");
        assert_eq!(
            (out.as_str(), err.matches(NOTE).count()),
            (ids, 1),
            "{cond}"
        );
    }
    // the translated forms
    for (cond, form) in [
        (".v == null", r#"/events/*[!/v[:kind != "null"]]/id::"#),
        (".v != null", r#"/events/*[/v[:kind != "null"]]/id::"#),
        (
            r#".v < "b""#,
            r#"/events/*[(/v:: < "b" || !/v[:kind != "null"])]/id::"#,
        ),
    ] {
        let filter = format!(".events[] | select({cond}) | .id");
        let (out, _, ran) = qua(&d, &["--jq", "--expand", &filter]);
        assert!(ran, "{filter}");
        assert_eq!(out, form, "{filter}");
    }
}
