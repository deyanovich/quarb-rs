//! The unit trait `<_h>` in query expressions (spec: Projectors, the
//! unit trait; ruling 2026-11-08): the model's `<_km>` admitted on a
//! projection — a declaration where a typed projector stands, a value
//! right of `=`, as an operand or as a body; convert's rule plus the
//! minting of bare numbers.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-unit-trait-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("leg.json"),
        r#"{"time": "110 min", "n": 12, "fare": "155 EUR", "km": 1235, "legs": ["90 min", "2 h", 30]}"#,
    )
    .unwrap();
    let db = rusqlite::Connection::open(dir.join("flights.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE airports (code TEXT PRIMARY KEY, city TEXT);
         CREATE TABLE flights (id INTEGER PRIMARY KEY, carrier TEXT, origin TEXT, dest TEXT,
                               duration TEXT, fare TEXT, km INTEGER);
         INSERT INTO airports VALUES ('LJU','Ljubljana'),('IST','Istanbul');
         INSERT INTO flights VALUES (1,'swissair','LJU','IST','130 min','155 EUR',1235);",
    )
    .unwrap();
    std::fs::write(
        dir.join("flights.model"),
        "ref /flights/*::origin --> /airports/*[::code = $];\n\
         ref /flights/*::dest --> /airports/*[::code = $];\n\
         edge /flights/*: ::origin -- ::dest as ::carrier weights(::duration; ::fare; ::km<_km>);\n",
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

fn qua(dir: &Path, args: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(command_line(args))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout).unwrap().trim().to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let (success, out, err) = qua(dir, args);
    assert!(success, "{args:?}: {err}");
    out
}

fn refused(dir: &Path, args: &[&str]) -> String {
    let (success, out, err) = qua(dir, args);
    assert!(!success, "{args:?} answered: {out}");
    err
}

#[test]
fn a_unit_trait_stands_as_a_value() {
    let d = fixture("value");
    let q = |query: &str| ok(&d, &[query, "leg.json"]);
    // a quantity of the dimension, written in the unit, convert's rule
    assert_eq!(q("^ | ::time<_h>"), "1.83333333333333_h");
    assert_eq!(q("^ | ::time<_min>"), "110_min");
    // a bare number is minted in the unit, not converted
    assert_eq!(q("^ | ::n<_h>"), "12_h");
    assert_eq!(q("^ | ::km<_mi>"), "1235_mi");
    assert_eq!(q("^ | ::km<_km>"), "1235_km");
    // another dimension does not read: null, as convert answers
    assert_eq!(q("^ | ::fare<_h>"), "null");
    assert_eq!(q("^ | ::fare<_USD>"), "null");
    assert_eq!(q("^ | ::fare<_EUR>"), "155_EUR");
    // a list item by item
    assert_eq!(q("^ | ::legs<_h>"), "@(1.5_h; 2_h; 30_h)");
    // right of `=` the key stays undeclared, the value converted
    assert_eq!(q("^ | %(h = ::time<_h>)"), "%(h = 1.83333333333333_h)");
    // the header reports the inferred type under the star, as for
    // any undeclared field; the declared key reads back its unit
    assert_eq!(q("^ | %(h = ::time<_h>) | :::header"), "@(:h<*; duration>)");
    assert_eq!(q("^ | %(h<_h> = ::time) | :::header"), "@(:h<_h>)");
    // as an operand
    assert_eq!(q("^ | (::time<_h> | magnitude)"), "1.83333333333333");
    assert_eq!(q("^ | ::n<_h> + 1_h"), "13_h");
    // in a predicate: legal and idle, the criterion converting anyway
    assert_eq!(q("^ | [::time<_h> > 1_h] | ::n"), "12");
    assert_eq!(q("^ | [::time<_h> > 2_h] | ::n"), "");
    // a type trait as a value is the type on a read (ruling
    // 2026-11-29, "A type stands on a read in the same way"): the
    // value cast, on a bare projection, on a held value and right
    // of `=`, where the key stays undeclared. All three were
    // refused, "a trait describes a field, never a value".
    assert_eq!(q("^ | ::n<int> + 1"), "13");
    assert_eq!(q("^ | .n(::n) | $.n<int> + 1"), "13");
    assert_eq!(q("^ | %(k = ::n<int>)"), "%(k = 12)");
    assert_eq!(q("^ | %(k = ::n<int>) | :::header"), "@(:k<*; int>)");
    // what does not read under the type is null, and told
    let (success, out, err) = qua(&d, &["^ | ::time<int>", "leg.json"]);
    assert!(success, "{err}");
    assert_eq!(out, "null");
    assert!(
        err.contains(
            "warning NOT_OF_TYPE (::time<int>): '<int>' reads a value as int: 1 value does \
             not read as int (\"110 min\") and answers null."
        ),
        "{err}"
    );
    // the star declares a column and stands on no value, as before
    let e = refused(&d, &["^ | ::n<*>", "leg.json"]);
    assert!(
        e.contains("'::n<*>' declares a column and reads nothing: a read has no column to declare"),
        "{e}"
    );
    let e = refused(&d, &["^ | %(k = ::n<*>)", "leg.json"]);
    assert!(e.contains("right of '=' declares nothing"), "{e}");
}

#[test]
fn a_unit_trait_declares_a_field_where_a_typed_projector_stands() {
    let d = fixture("declare");
    let q = |query: &str| ok(&d, &[query, "leg.json"]);
    // the record key and the bare item
    assert_eq!(
        q("^ | %(hours<_h> = ::time)"),
        "%(hours = 1.83333333333333_h)"
    );
    assert_eq!(q("^ | %(::time<_h>)"), "%(time = 1.83333333333333_h)");
    assert_eq!(q("^ | %(::n<_h>; ::km<_km>)"), "%(n = 12_h; km = 1235_km)");
    // the header item, the bare typed projector over the topic's
    // fields: the declaration read back, the type listed; a value
    // right of `=` leaves the column undeclared
    assert_eq!(
        q("^ | %(::time) | #(:time<_h>) | :::header"),
        "@(:time<_h>)"
    );
    assert_eq!(q("^ | %(::time) | #(:time<_h>) | type"), "_h");
    assert_eq!(
        q("^ | %(::time; ::n) | #(:time<_h>; :n<_mi>) | :time"),
        "@(1.83333333333333_h)"
    );
    assert_eq!(q("^ | #(t = ::time<_h>) | :::header"), "@(:t<*; duration>)");
    // a value that does not read refuses on build, naming the field
    let e = refused(&d, &["^ | %(h<_h> = ::fare)", "leg.json"]);
    assert!(
        e.contains("'h' is declared _h, and holds \"155 EUR\", which does not cast to it"),
        "{e}"
    );
    let e = refused(&d, &["^ | %(::fare) | #(:fare<_h>)", "leg.json"]);
    assert!(
        e.contains(
            "column 'fare' is declared _h, and row 1 holds \"155 EUR\", which does not cast to it"
        ),
        "{e}"
    );
    // the star reports a type, never a unit
    let e = refused(&d, &["^ | %(::time<*; _h>)", "leg.json"]);
    assert!(
        e.contains("the star reports a type, and '_h' is a unit"),
        "{e}"
    );
}

#[test]
fn a_unit_trait_names_a_unit_the_query_knows_and_glues_to_a_projection() {
    let d = fixture("admit");
    // an unknown or refused spelling, with convert's pointer
    let e = refused(&d, &["^ | ::time<_KB>", "leg.json"]);
    assert!(
        e.contains("'<_KB>': no unit 'KB' (kB is 1000 B, KiB is 1024 B)"),
        "{e}"
    );
    let e = refused(&d, &["^ | %(q<_quux> = ::n)", "leg.json"]);
    assert!(e.contains("'<_quux>': no unit 'quux'"), "{e}");
    // a unit without its underscore is a type word, and none
    let e = refused(&d, &["^ | %(::time<h>)", "leg.json"]);
    assert!(
        e.contains("a unit is written with its underscore, '<_h>'"),
        "{e}"
    );
    // on a literal or a parenthesized expression: the road is convert
    let e = refused(&d, &["^ | %(x = 12<_h>)", "leg.json"]);
    assert!(
        e.contains("puts a unit trait on a value") && e.contains("| convert(h)"),
        "{e}"
    );
    let e = refused(&d, &["^ | %(x = (::n + 1)<_h>)", "leg.json"]);
    assert!(e.contains("puts a unit trait on a value"), "{e}");
}

#[test]
fn the_edge_cursor_and_the_register_take_the_unit_trait() {
    let d = fixture("edge");
    let m = ["--model", "flights.model"];
    let q = |query: &str| ok(&d, &[&m[..], &[query, "flights.db"]].concat());
    // lang's six lines on the LJU edge ('130 min', 1235 km, '155 EUR')
    assert_eq!(
        q("/airports/LJU | ->*[..1] | %($-::carrier; hours<_h> = $-::duration)"),
        "%(carrier = \"swissair\"; hours = 2.16666666666667_h)"
    );
    assert_eq!(
        q("/airports/LJU | ->*[..1] | $-::duration<_h>"),
        "2.16666666666667_h"
    );
    assert_eq!(q("/airports/LJU | ->*[..1] | $-::km<_km>"), "1235_km");
    assert_eq!(q("/airports/LJU | ->*[..1] | $-::km<_mi>"), "1235_mi");
    assert_eq!(q("/airports/LJU | ->*[..1] | $-::fare<_h>"), "null");
    let e = refused(
        &d,
        &[
            &m[..],
            &[
                "/airports/LJU | ->*[..1] | %(h<_h> = $-::fare)",
                "flights.db",
            ],
        ]
        .concat(),
    );
    assert!(e.contains("'h' is declared _h, and holds"), "{e}");
    // the register and the walk's facts. On a value the query holds
    // the trait only converts (ruling 2026-11-21): the text '130
    // min' in a regula is no quantity and answers null, where it
    // read 2.16666666666667_h until 0.73; the unit is declared
    // where the property is read, and the held quantity converts
    assert_eq!(
        q("/airports/LJU | ->*[..1] | .d($-::duration) | $.d<_h>"),
        "null"
    );
    assert_eq!(
        q("/airports/LJU | ->*[..1] | .d($-::duration<_min>) | $.d<_h>"),
        "2.16666666666667_h"
    );
    assert_eq!(
        q("/airports/LJU(->*){;5_h} | $total<_min>"),
        "0_min\n130_min"
    );
}

/// The warning lines of a run that answered, in order.
fn warned(dir: &Path, args: &[&str]) -> (String, Vec<String>) {
    let (success, out, err) = qua(dir, args);
    assert!(success, "{args:?}: {err}");
    (out, err.lines().map(str::to_string).collect())
}

/// On a value the query holds the unit trait only converts, so what
/// is no quantity there answers null: a unit left undeclared, most
/// likely, and the run says so when it ends (NOT_A_QUANTITY, ruling
/// 2026-11-21): once for the spelling, with the count, the first
/// value and the two spellings that read it. A null and a quantity
/// of another dimension answer null in silence.
#[test]
fn the_unit_trait_on_a_held_value_warns_of_what_is_no_quantity() {
    let d = fixture("warns");
    let m = ["--model", "flights.model"];
    // the ruling's own query: the edge's duration is the text '130
    // min', and the unit belongs where the property is read
    let (out, err) = warned(
        &d,
        &[
            &m[..],
            &[
                "/airports/LJU | ->*[..1] | .d($-::duration) | $.d<_h>",
                "flights.db",
            ],
        ]
        .concat(),
    );
    assert_eq!(out, "null");
    assert_eq!(
        err,
        [
            "warning NOT_A_QUANTITY ($.d<_h>): '<_h>' on a held value takes a quantity: 1 value \
          is of another kind (text \"130 min\") and answers null; write the unit where the \
          value is pushed ('.d(::prop<_h>)') or apply it to the held value ('$.d | unit(h)'). \
          Spell it another way: qua man NOT_A_QUANTITY"
        ]
    );
    let (out, err) = warned(
        &d,
        &[
            &m[..],
            &[
                "/airports/LJU | ->*[..1] | .d($-::duration<_h>) | $.d",
                "flights.db",
            ],
        ]
        .concat(),
    );
    assert_eq!((out.as_str(), err.len()), ("2.16666666666667_h", 0));
    let q = |query: &str| warned(&d, &[query, "leg.json"]);
    // a number, and the command that applies a unit to it
    let (out, err) = q("= 7 | .x | $.x<_km>");
    assert_eq!(out, "null");
    assert_eq!(
        err,
        [
            "warning NOT_A_QUANTITY ($.x<_km>): '<_km>' on a held value takes a quantity: 1 \
          value is of another kind (a number 7) and answers null; write the unit where the \
          value is pushed ('.x(::prop<_km>)') or apply it to the held value ('$.x | \
          unit(km)'). Spell it another way: qua man NOT_A_QUANTITY"
        ]
    );
    assert_eq!(q("= 7 | .x | $.x | unit(km)"), ("7_km".to_string(), vec![]));
    // the items of a list are counted, the first shown; the quantity
    // of another dimension and the null among them are not counted.
    // The command reads a list item by item (ruling 2026-11-21: "unit
    // maps a list"), so the spelling is the held value's own
    let (out, err) = q("= @(1500_m; 2_h; 5; \"2 km\"; null; true) | .arr | $.arr<_km>");
    assert_eq!(out, "@(1.5_km; null; null; null; null; null)");
    assert_eq!(
        err,
        [
            "warning NOT_A_QUANTITY ($.arr<_km>): '<_km>' on a held value takes a quantity: 3 \
          values are of another kind (the first: a number 5) and answer null; write the unit \
          where the value is pushed ('.arr(::prop<_km>)') or apply it to the held value \
          ('$.arr | unit(km)'). Spell it another way: qua man NOT_A_QUANTITY"
        ]
    );
    assert_eq!(
        q("= @(1500_m; 5; \"2 km\") | .arr | $.arr | unit(km)"),
        ("@(1.5_km; 5_km; 2_km)".to_string(), vec![])
    );
    // the bare word reads each item's unit
    assert_eq!(
        q("= @(1_km; 3_min; \"x\") | unit"),
        ("@(\"km\"; \"min\"; null)".to_string(), vec![])
    );
    assert_eq!(
        q("= @(1; \"2 min\"; 3_min) | unit(h)"),
        ("@(1_h; 0.0333333333333333_h; 0.05_h)".to_string(), vec![])
    );
    // one line for a spelling however often it is read, a line for
    // each spelling; the trait right of '=' is the same trait
    let (out, err) = q("= 7 | .x | %(a = $.x<_km>; b = $.x<_km>; c = $.x<_m>)");
    assert_eq!(out, "%(a = null; b = null; c = null)");
    assert_eq!(err.len(), 2, "{err:?}");
    assert!(
        err[0].starts_with(
            "warning NOT_A_QUANTITY ($.x<_km>): '<_km>' on a held value takes a quantity: 2 \
             values are of another kind (the first: a number 7) and answer null; "
        ) && err[1].starts_with("warning NOT_A_QUANTITY ($.x<_m>): "),
        "{err:?}"
    );
    // a regula with no name of its own, and a walk's fact: the
    // remedy names no push
    let (_, err) = q("= 7 | .x | $.<_km>");
    assert_eq!(
        err,
        [
            "warning NOT_A_QUANTITY ($.<_km>): '<_km>' on a held value takes a quantity: 1 value \
          is of another kind (a number 7) and answers null; write the unit where the value \
          is read or apply it to the held value ('$. | unit(km)'). Spell it another way: qua \
          man NOT_A_QUANTITY"
        ]
    );
    // quiet: a quantity converted, one of another dimension, a null,
    // the trait where data is read, and the trait on the key
    for (query, answer) in [
        ("= 1500_m | .x | $.x<_km>", "1.5_km"),
        ("= 2_h | .x | $.x<_km>", "null"),
        ("= null | .x | $.x<_km>", "null"),
        ("= %(d = 7) | :d<_km>", "7_km"),
        ("= %(d = 7) | %(a = :d<_km>)", "%(a = 7_km)"),
        ("= 7 | .x | %(a<_km> = $.x)", "%(a = 7_km)"),
    ] {
        assert_eq!(q(query), (answer.to_string(), vec![]), "{query}");
    }
}

/// A walk's facts under the trait (the last rulings of 2026-11-21).
/// The number a count brace puts among the totals is no slip of the
/// query's: under `@total<_u>` it answers null in silence, as
/// `$total<_u>` does under a brace of another dimension. `$steps` and
/// `$iter` are counts, which carry no unit: the warning says so and
/// names no spelling (`| unit(h)` would turn two legs into two hours).
#[test]
fn a_walks_counts_under_the_trait_warn_in_their_own_words() {
    let d = fixture("counts");
    let m = ["--model", "flights.model"];
    let walk = "/airports/LJU(->*){1;2}{;300_EUR}";
    let run = |tail: &str| {
        let query = format!("{walk} | {tail}");
        warned(&d, &[&m[..], &[query.as_str(), "flights.db"]].concat())
    };
    // the totals: a count and a fare
    assert_eq!(run("@total"), ("@(1; 155_EUR)".to_string(), vec![]));
    assert_eq!(
        run("@total<_EUR>"),
        ("@(null; 155_EUR)".to_string(), vec![])
    );
    assert_eq!(run("$total<_h>"), ("null".to_string(), vec![]));
    // the counts
    let (out, err) = run("$steps<_h>");
    assert_eq!(out, "null");
    assert_eq!(
        err,
        [
            "warning NOT_A_QUANTITY ($steps<_h>): '<_h>' on a held value takes a quantity, and a \
          count carries no unit: 1 value is of another kind (a number 1) and answers null. \
          Spell it another way: qua man NOT_A_QUANTITY"
        ]
    );
    let (out, err) = run("$iter<_h>");
    assert_eq!(out, "null");
    assert_eq!(
        err,
        [
            "warning NOT_A_QUANTITY ($iter<_h>): '<_h>' on a held value takes a quantity, and a \
          count carries no unit: 1 value is of another kind (a number 1) and answers null. \
          Spell it another way: qua man NOT_A_QUANTITY"
        ]
    );
}
