//! The review of 2026-11-23: values, reducers and tables. Each test
//! is one finding of the review or one ruling it led to, held on the
//! `qua` program, since several of them are a warning or a refusal
//! beside an answer.

use std::path::PathBuf;

/// One run of `qua`: the output's lines, the diagnostics, whether it
/// answered.
struct Ran {
    out: Vec<String>,
    err: String,
    ok: bool,
}

fn qua(args: &[&str]) -> Ran {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    Ran {
        out: String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect(),
        err: String::from_utf8_lossy(&out.stderr).to_string(),
        ok: out.status.success(),
    }
}

/// The answer of a query that answers, with nothing said beside it.
fn quiet(q: &str) -> Vec<String> {
    let r = qua(&[q]);
    assert!(r.ok, "{q}: {}", r.err);
    assert_eq!(r.err, "", "{q}");
    r.out
}

/// The diagnostics of a query that is refused.
fn refused(q: &str) -> String {
    let r = qua(&[q]);
    assert!(!r.ok, "{q}: expected a refusal, got {:?}", r.out);
    r.err
}

fn fixture(tag: &str, name: &str, text: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-review1123-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(name);
    std::fs::write(&file, text).unwrap();
    file
}

/// `mod` and `idiv` beside a quantity keep the null that propagates:
/// a side with no reading, a null or text that is no number, answers
/// null as it does under `+`, `*` and `div`. It fell through to the
/// refusal written for a number by a quantity, so one null cell of a
/// column ended the run. That refusal keeps its own case.
#[test]
fn a_side_with_no_reading_is_null_under_mod_beside_a_quantity() {
    for q in [
        "= 10_km mod null",
        "= null mod 10_km",
        "= 10_km idiv null",
        r#"= 10_km mod "x""#,
    ] {
        assert_eq!(quiet(q), ["null"], "{q}");
    }
    // as its neighbours answer
    assert_eq!(quiet("= 10_km div null"), ["null"]);
    assert_eq!(quiet(r#"= "x" + 10_km"#), ["null"]);
    // text that spells a number is the number
    assert_eq!(quiet(r#"= 10_km mod "3""#), ["1_km"]);
    assert_eq!(quiet("= 10_km mod 3"), ["1_km"]);
    assert!(refused("= 10 mod 3_km").contains("a number by a quantity is not defined"));
}

/// A list among quantities is skipped as it is among bare numbers,
/// and the warning that says so tells of the answer given: it voided
/// the fold, so the answer was null beside a warning that the list
/// "was skipped beside the numbers". Unit text is taken as a quantity
/// is: beside it the list was skipped without the word, and with
/// nothing else in the input the refusal called unit text "lists, not
/// numbers".
#[test]
fn a_list_among_quantities_is_skipped_and_said() {
    for (q, answer) in [
        ("= @(5_km; 3_km; @(1; 2)) | ... @| sum", "8_km"),
        ("= @(5_km; 3_km; @(1; 2)) | sum", "8_km"),
        (r#"= @("5 km"; "3 km"; @(1; 2)) | ... @| sum"#, "8_km"),
        ("= @(5_km; @(1; 2)) | ... @| mean", "5_km"),
        ("= @(5; 3; @(1; 2)) | ... @| sum", "8"),
    ] {
        let r = qua(&[q]);
        assert!(r.ok, "{q}: {}", r.err);
        assert_eq!(r.out, [answer], "{q}");
        assert!(
            r.err.contains("warning LISTS_SKIPPED")
                && r.err
                    .contains("1 value is a list (@(1; 2)) and was skipped beside the numbers"),
            "{q}: {}",
            r.err
        );
    }
    // a record among them is left out as among numbers, and told by
    // its own line (a11f330e: it was skipped without a word)
    for (q, answer) in [
        ("= @(5_km; 3_km; %(a = 1)) | ... @| sum", "8_km"),
        ("= @(5; 3; %(a = 1)) | ... @| sum", "8"),
    ] {
        let r = qua(&[q]);
        assert!(r.ok, "{q}: {}", r.err);
        assert_eq!(r.out, [answer], "{q}");
        assert_eq!(
            r.err,
            "warning NOT_NUMERIC (pipeline): sum reads numbers and quantities: 1 value is of \
             another kind (a record %(a = 1)) and was left out\n",
            "{q}"
        );
    }
    // without the list nothing is said
    assert_eq!(quiet(r#"= @("5 km"; "3 km") | ... @| sum"#), ["8_km"]);
}

/// The refusal of a reducer over lists and nothing it takes names
/// the forms of its own pipe, and each form named answers. One list
/// that holds lists was refused with the context's forms, the first
/// of them `| sum`, the spelling refused. Threads that hold lists
/// keep those forms. An instant beside a list is nothing a numeric
/// reducer takes: the refusal, not a null beside a warning.
#[test]
fn a_reducer_over_lists_names_the_forms_of_its_own_pipe() {
    // one list that holds lists, after the plain pipe
    let e = refused("= @(@(1; 2; 3); @(2)) | sum");
    assert!(
        e.contains("sum: the list holds lists, not numbers")
            && e.contains("'$| sum' reduces each list")
            && e.contains("'| flatten | sum' reduces all their items"),
        "{e}"
    );
    assert_eq!(quiet("= @(@(1; 2; 3); @(2)) $| sum"), ["@(6; 2)"]);
    assert_eq!(quiet("= @(@(1; 2; 3); @(2)) | flatten | sum"), ["8"]);
    let e = refused("= @(@(1; 2; 3); @(2)) | max");
    assert!(
        e.contains("max: the list holds lists, not values it compares")
            && e.contains("'$| max' reduces each list")
            && e.contains("'| flatten | max' reduces all their items"),
        "{e}"
    );
    assert_eq!(quiet("= @(@(1; 2; 3); @(2)) $| max"), ["@(3; 2)"]);
    assert_eq!(quiet("= @(@(1; 2; 3); @(2)) | flatten | max"), ["3"]);
    // threads that hold lists, after the aggregation pipe
    let e = refused("= @(@(1; 2; 3); @(2)) | ... @| sum");
    assert!(
        e.contains("sum: the input holds lists, not numbers")
            && e.contains("'| sum' reduces each list")
            && e.contains("'| ... @| sum' reduces all their items"),
        "{e}"
    );
    assert_eq!(quiet("= @(@(1; 2; 3); @(2)) | ... | sum"), ["6", "2"]);
    assert_eq!(quiet("= @(@(1; 2; 3); @(2)) | ... | ... @| sum"), ["8"]);
    // an instant is nothing a numeric reducer takes
    let e = refused("= @(2024-01-01; @(1; 2)) | ... @| sum");
    assert!(e.contains("sum: the input holds lists, not numbers"), "{e}");
    assert!(!e.contains("LISTS_SKIPPED"), "{e}");
}

/// The list view of a record that is no record of columns is the
/// list of that one record (spec, Lists: "a value that is no list is
/// the list of that one value"), as `@| @` answers it. It was
/// refused. A record of columns is still the list of its rows.
#[test]
fn a_record_that_is_no_columns_is_a_list_of_one_under_the_view() {
    assert_eq!(quiet("= %(a = 1) | @"), ["@(%(a = 1))"]);
    assert_eq!(quiet("= %(a = 1) | rows"), ["@(%(a = 1))"]);
    assert_eq!(quiet("= %(a = 1) @| @"), ["@(%(a = 1))"]);
    assert_eq!(
        quiet("= %(a = 1; b = @(1; 2)) | @"),
        ["@(%(a = 1; b = @(1; 2)))"]
    );
    assert_eq!(
        quiet("= %(a = @(1; 2); b = @(3; 4)) | @"),
        ["@%(@(a; b); %(1; 3); %(2; 4))"]
    );
}

/// Containment in text is equality whatever the text also reads as
/// (spec: Containment, a scalar contains itself). Text of four to six
/// digits reads as a year and the number beside it has no calendar
/// reading, so `1999 <<= "1999"` was false where `123 <<= "123"` is
/// true, and its negation true. A date is still within the year.
#[test]
fn containment_in_text_that_spells_a_year_is_still_equality() {
    for (q, answer) in [
        (r#"= 1999 <<= "1999""#, "true"),
        (r#"= 123456 <<= "123456""#, "true"),
        (r#"= 123 <<= "123""#, "true"),
        (r#"= "1999" >>= 1999"#, "true"),
        (r#"= 2024 !<<= "2024""#, "false"),
        (r#"= 1998 <<= "1999""#, "false"),
        (r#"= 1999-05-01 <<= "1999""#, "true"),
        (r#"= 2001-05-01 <<= "1999""#, "false"),
    ] {
        assert_eq!(quiet(q), [answer], "{q}");
    }
}

/// A numeric command that has no reading of a quantity leaves it as
/// it is, as text is left: `factorial` and `choose` took it for a
/// number out of range and answered null, because the question was
/// asked of the warning's wording, which differs for those two.
#[test]
fn a_quantity_passes_a_command_with_no_reading_of_one() {
    for (q, answer) in [
        (r#"= @(5_km; "x"; 3) | factorial"#, r#"@(5_km; "x"; 6)"#),
        (r#"= @(5_km; "x"; 4) | sqrt"#, r#"@(5_km; "x"; 2.0)"#),
        ("= @(5_km; 4) | choose(2)", "@(5_km; 6)"),
    ] {
        let r = qua(&[q]);
        assert!(r.ok, "{q}: {}", r.err);
        assert_eq!(r.out, [answer], "{q}: {}", r.err);
    }
    // the rounders work in the quantity's written unit
    assert_eq!(quiet("= 5.4_km | round"), ["5_km"]);
}

/// From nothing no draw is made, with replacement or without: the
/// advice was "draw 0 or fewer, or write --replace", and `--replace`
/// is refused there too. Drawing nothing from nothing is nothing.
#[test]
fn a_draw_from_nothing_says_so() {
    for q in [
        "= @() | sample(--seed=1)",
        "= @() | sample(--replace --seed=1)",
    ] {
        let e = refused(q);
        assert!(
            e.contains("sample: there is nothing to draw from"),
            "{q}: {e}"
        );
        assert!(!e.contains("or fewer"), "{q}: {e}");
    }
    assert_eq!(quiet("= @() | sample(0; --seed=1)"), ["@()"]);
    let e = refused("= @(1; 2) | sample(3; --seed=1)");
    assert!(
        e.contains("3 of 2 cannot be drawn without replacement: draw 2 or fewer"),
        "{e}"
    );
}

/// An association whose reads are lists is refused after the plain
/// pipe as after the aggregation pipe (ruling 2026-11-23: "refuse").
/// It answered a null without a word, the refusal standing in one of
/// two copies of the pairing. What pairs numbers keeps its answer.
#[test]
fn an_association_over_list_reads_is_refused_after_the_plain_pipe_too() {
    let e = refused("= @(%(a = @(1; 2); b = 3); %(a = @(4); b = 5)) | corr(:a; :b)");
    assert!(
        e.contains("corr: the reads are lists, not numbers")
            && e.contains(
                "'| corr(a; b)' pairs one number with one number for each item of the list"
            ),
        "{e}"
    );
    let e = refused("= @(%(a = @(1; 2); b = 3); %(a = @(4); b = 5)) | ... @| corr(:a; :b)");
    assert!(
        e.contains("corr: the reads are lists, not numbers")
            && e.contains("'| %(a = :a; b = :b) | # | corr(:a; :b)'"),
        "{e}"
    );
    // one thread that holds the two lists itself, a record or a node
    // (found by lang, 2026-11-24): it answered null without a word,
    // and the refusal after `@|` named that very form. Both name the
    // form that answers, the two lists as a table's columns.
    let e = refused("= %(a = @(1; 2; 3); b = @(2; 4; 7)) | corr(:a; :b)");
    assert!(
        e.contains(
            "corr: the reads are lists, not numbers — a thread that holds two lists pairs \
             their items as a table's columns, '| %(a = :a; b = :b) | # | corr(:a; :b)'"
        ),
        "{e}"
    );
    assert_eq!(
        quiet("= %(a = @(1; 2; 3); b = @(2; 4; 7)) | %(a = :a; b = :b) | # | corr(:a; :b)"),
        ["0.9933992677987828"]
    );
    // one pair of numbers is no association, and says nothing
    assert_eq!(quiet("= %(a = 1; b = 2) | corr(:a; :b)"), ["null"]);
    let r = quiet("= @(%(a = 1; b = 3); %(a = 2; b = 5); %(a = 3; b = 9)) | corr(:a; :b)");
    assert!(r[0].starts_with("0.98198"), "{r:?}");
}

/// A column name written twice is refused where the table is made,
/// as a record that names a field twice is (ruling 2026-11-23:
/// "refuse"). The table stood: `| csv` wrote one of its two columns,
/// and the record array answered the second value under both names.
#[test]
fn a_column_named_twice_is_refused_where_the_table_is_made() {
    let e = refused("= #(@(a; a); %(1; 2))");
    assert!(
        e.contains(
            "the table's header names the column 'a' twice: every column has a name of its own"
        ),
        "{e}"
    );
    let e = refused("= @%(@(a; a); %(1; 2))");
    assert!(
        e.contains("the record array's header names the column 'a' twice"),
        "{e}"
    );
    for q in [
        r#"= @(1; 2) | #(--header=@("a"; "a"))"#,
        "= @(1; 2) | #(--header=@(:a<int>; :a<text>))",
        r#"= #(@(a; b); %(1; 2)) | #(--header=@("b"; "b"))"#,
    ] {
        let e = refused(q);
        assert!(
            e.contains("#(--header=…) names the column")
                && e.contains("twice: every column has a name of its own"),
            "{q}: {e}"
        );
    }
    assert_eq!(
        quiet(r#"= #(@(a; b); %(1; 2)) | #(--header=@("b"; "a"))"#),
        ["#(@(b; a);", "  %(2; 1))"]
    );
    let e = refused(r#"= #(%("a"; "a"); %(1; 2)) | row-to-header"#);
    assert!(
        e.contains("row-to-header: the row lifted names the column 'a' twice"),
        "{e}"
    );
    assert_eq!(
        quiet(r#"= #(%("a"; "b"); %(1; 2)) | row-to-header"#),
        ["#(@(a; b);", "  %(1; 2))"]
    );
}

/// Pivot's column keys are classed as values, as its row keys are
/// (ruling 2026-11-23: "yes, class columns as values"), the column
/// titled by the text of the first key met in its class. They were
/// classed by their text: two spellings of one length made one row
/// and two columns.
#[test]
fn pivots_column_keys_are_classed_as_values() {
    assert_eq!(
        quiet(r#"= #(@(k; c; v); %("a"; 2_km; 10); %("b"; 2000_m; 20)) | pivot"#),
        [r#"#(@(k; "2_km");"#, r#"  %("a"; 10);"#, r#"  %("b"; 20))"#]
    );
    // as the rows always were
    assert_eq!(
        quiet(r#"= #(@(k; c; v); %(2_km; "a"; 10); %(2000_m; "b"; 20)) | pivot"#),
        ["#(@(k; a; b);", "  %(2_km; 10; 20))"]
    );
    assert_eq!(
        quiet("= @(%(r = 1; c = 1; v = 10); %(r = 2; c = 1.0; v = 20)) | ... @| pivot(:r; :c; :v)"),
        [r#"#(@(r; "1");"#, "  %(1; 10);", "  %(2; 20))"]
    );
    // one cell written twice is still said
    let e = refused(r#"= #(@(k; c; v); %("a"; 2_km; 10); %("a"; 2000_m; 20)) | pivot"#);
    assert!(
        e.contains("pivot: two values for row 'a', column '2_km'"),
        "{e}"
    );
}

/// A quoted key in a record array is its text: the marker a quoted
/// key travels with stayed in the field's name, so a read by the name
/// missed the field, and a header column of that name stood beside it
/// as a second field.
#[test]
fn a_quoted_key_in_a_record_array_is_its_text() {
    assert_eq!(quiet(r#"= @%(@(a); %("b" = 1; 2)) | ... | :b"#), ["1"]);
    assert_eq!(
        quiet(r#"= @%(@(a; "b c"); %("b c" = 1; 2))"#),
        [r#"@(%(a = 2; "b c" = 1))"#]
    );
}

/// A row's key is its text and whether it was quoted, one value from
/// the parser to the row's reader. The quoting travelled as a NUL at
/// the head of the name, which each reader had to take off, and three
/// did not: a node overwritten by a quoted key was refused for a
/// property named by the byte and the text, the refusal of the
/// retired record header printed the byte, and the reflection of a
/// row carried it.
#[test]
fn a_rows_quoted_key_is_its_text_wherever_it_is_read() {
    for key in ["matcher", "\"matcher\""] {
        assert_eq!(
            quiet(&format!(r#"= syntax:step("/"; "a") ++! %({key} = "b")"#)),
            ["q(/b)"],
            "{key}"
        );
    }
    let e = refused(r#"= syntax:step("/"; "a") ++! %("nothing" = "b")"#);
    assert!(
        e.contains("++!: a step node has no property 'nothing'"),
        "{e:?}"
    );
    let e = refused(r#"= @(1; 2) | #(--header=%("zip" = "text"))"#);
    assert!(e.contains("'#(--header=@(:zip<text>))'"), "{e:?}");
    // the quoting still decides what a key of a record is: a bare
    // one reads as the literal it spells, a quoted one stays text
    assert_eq!(
        quiet(r#"= %(a = 1) ++ %(2 = "n"; "3" = "t") | keys | ... | type"#),
        ["text", "int", "text"]
    );
}

/// An adapter's refusal of a malformed target quotes the target with
/// what is secret in it replaced. Eighteen adapters quoted it as it
/// was written, the value of an option that carries a secret and all
/// (`az://?sig=…` with no account printed the signature). None of
/// these targets is opened: each is refused where it is read.
#[test]
fn a_malformed_target_is_quoted_without_its_secret() {
    for (target, shown) in [
        ("az://?sig=SECRETSIG", "objstore target: az://?sig=*** ("),
        (
            "s3://?secret=SECRETKEY",
            "objstore target: s3://?secret=*** (",
        ),
        (
            "imaps:///INBOX?password=SECRETPW",
            "imap target: imaps:///INBOX?password=*** (",
        ),
        // (BigQuery takes no option that carries a secret: the one it
        // is handed is refused by its name, bf7ae073, the value unsaid)
        (
            "bigquery://?access_token=SECRETTOK",
            "bigquery target: unknown option 'access_token=': the target takes account= (",
        ),
        (
            "athena://?token=SECRETTOK",
            "athena target: athena://?token=*** (",
        ),
    ] {
        let r = qua(&["/*", target]);
        assert!(!r.ok, "{target}");
        assert!(r.err.contains(shown), "{target}: {}", r.err);
        assert!(!r.err.contains("SECRET"), "{target}: {}", r.err);
    }
}

/// `unit` reads a structure as the other quantity words do (ruling
/// 2026-11-24: "I would make unit(KiB) apply the unit to the record,
/// field by field, as well as the entire table, cell by cell, by
/// default"). A record answered null in silence and a table was
/// refused, where `convert` and `magnitude` read both.
#[test]
fn unit_reads_a_record_and_a_table_item_by_item() {
    assert_eq!(
        quiet("= %(a = 1024; b = 2048) | unit(KiB)"),
        ["%(a = 1024_KiB; b = 2048_KiB)"]
    );
    assert_eq!(
        quiet("= %(a = 1024_KiB; b = 2_MiB) | unit"),
        [r#"%(a = "KiB"; b = "MiB")"#]
    );
    assert_eq!(
        quiet("= %(a = 1024_KiB; b = 2_MiB) | unit(MiB)"),
        ["%(a = 1_MiB; b = 2_MiB)"]
    );
    assert_eq!(
        quiet("= #(@(a; b); %(1024; 2048)) | unit(KiB)"),
        ["#(@(a; b);", "  %(1024_KiB; 2048_KiB))"]
    );
    assert_eq!(
        quiet("= #(@(a; b); %(1024_KiB; 2_MiB)) | unit"),
        ["#(@(a; b);", r#"  %("KiB"; "MiB"))"#]
    );
    assert_eq!(
        quiet("= @(1024; 2048) | unit(KiB)"),
        ["@(1024_KiB; 2048_KiB)"]
    );
    // what does not read as a number is left as it is, where
    // `convert` answers null for what it cannot convert (ruling
    // 2026-11-24: "convert nulls what is not convertible, and unit
    // leaves it intact and only applies to numbers"): a table's
    // names stay beside the sizes that take the unit
    assert_eq!(
        quiet(r#"= %(name = "walk"; t = 90) | unit(min)"#),
        [r#"%(name = "walk"; t = 90_min)"#]
    );
    assert_eq!(
        quiet(r#"= #(@(name; t); %("walk"; 90); %("run"; 30)) | unit(min)"#),
        [
            "#(@(name; t);",
            r#"  %("walk"; 90_min);"#,
            r#"  %("run"; 30_min))"#
        ]
    );
    assert_eq!(
        quiet(r#"= @("a"; 2048; null) | unit(KiB)"#),
        [r#"@("a"; 2048_KiB; null)"#]
    );
    assert_eq!(quiet(r#"= "walk" | unit(min)"#), ["walk"]);
    // (a numeral in a text reads as a number)
    assert_eq!(quiet(r#"= "90" | unit(min)"#), ["90_min"]);
    assert_eq!(
        quiet(r#"= %(name = "walk"; t = 90) | convert(h)"#),
        ["%(name = null; t = null)"]
    );
}

/// `unit(U; --to=target)` applies the unit to one part of a
/// structure, named as `map` names it (ruling 2026-11-24: "--to
/// agreed"): a column of a table, a field of a record, several by a
/// list of projectors. It is `map(unit(U); --to=target)`.
#[test]
fn unit_takes_the_part_it_applies_to() {
    let table = r#"= #(@(name; size); %("a"; 1024); %("b"; 2048))"#;
    let targeted = quiet(&format!("{table} | unit(KiB; --to=:size)"));
    assert_eq!(
        targeted,
        [
            "#(@(name; size);",
            r#"  %("a"; 1024_KiB);"#,
            r#"  %("b"; 2048_KiB))"#
        ]
    );
    assert_eq!(
        quiet(&format!("{table} | map(unit(KiB); --to=:size)")),
        targeted
    );
    assert_eq!(
        quiet(r#"= %(name = "a"; size = 1024; n = 3) | unit(KiB; --to=:size)"#),
        [r#"%(name = "a"; size = 1024_KiB; n = 3)"#]
    );
    assert_eq!(
        quiet("= %(a = 1; b = 2; c = 3) | unit(KiB; --to=(:a; :b))"),
        ["%(a = 1_KiB; b = 2_KiB; c = 3)"]
    );
    // `convert` and `magnitude` the same ("yes, convert and magnitude
    // take --to as well")
    assert_eq!(
        quiet(r#"= %(name = "a"; size = 2048_KiB) | convert(MiB; --to=:size)"#),
        [r#"%(name = "a"; size = 2_MiB)"#]
    );
    assert_eq!(
        quiet(r#"= %(name = "a"; size = 2048_KiB) | magnitude(MiB; --to=:size)"#),
        [r#"%(name = "a"; size = 2)"#]
    );
    // a part the structure has not is refused ("--to should refuse a
    // column or field that is missing"): the three make no column as
    // `map` does, and a unit applied to nothing was a column of nulls
    let e = refused(&format!("{table} | unit(KiB; --to=:nothing)"));
    assert!(
        e.contains("unit: no column 'nothing' (the header: name, size)"),
        "{e}"
    );
    let e = refused(r#"= %(name = "a"; size = 1024) | convert(KiB; --to=:nothing)"#);
    assert!(
        e.contains("convert: no field 'nothing' (the fields: name, size)"),
        "{e}"
    );
}

/// A record keyed by numbers keeps the order it was read in on the
/// way out: the serializer took keys that are all numbers for a
/// list's ordinals and sorted them.
#[test]
fn a_record_keyed_by_numbers_keeps_its_order() {
    let f = fixture(
        "numbered",
        "m.json",
        r#"{"m": {"10": 1, "2": 2, "1": 3}, "l": [5, 6]}"#,
    );
    let f = f.to_str().unwrap();
    let r = qua(&["/m | json", f]);
    assert!(r.ok, "{}", r.err);
    assert_eq!(r.out, [r#"{"10": 1, "2": 2, "1": 3}"#]);
    let r = qua(&["/m | %", f]);
    assert_eq!(r.out, [r#"%("10" = 1; "2" = 2; "1" = 3)"#]);
    let r = qua(&["/l | json", f]);
    assert_eq!(r.out, ["[5, 6]"]);
}

/// A value that is no list, no record and no table is refused by its
/// own kind under `fields`, `keys` and `values`: it went on as a list
/// of one, and the refusal named text "a list".
#[test]
fn a_scalar_under_fields_is_named_by_its_kind() {
    for name in ["fields", "keys", "values"] {
        let e = refused(&format!(r#"= "a" | {name}"#));
        assert!(e.contains(&format!("{name}: {name} reads")), "{e}");
        assert!(e.contains("not text"), "{name}: {e}");
        assert!(!e.contains("list"), "{name}: {e}");
    }
    let e = refused("= 5 | fields");
    assert!(e.contains("not a number"), "{e}");
    // a list that is no list of records is still named a list
    let e = refused(r#"= @("a"; "b") | fields"#);
    assert!(e.contains("not a list"), "{e}");
    assert_eq!(quiet("= %(a = 1; b = 2) | keys"), [r#"@("a"; "b")"#]);
}

/// A null item of a list operand compares false in a predicate, as
/// it does where the comparison is a value (spec, A list operand: "a
/// null element comparing false"). The predicate handed the item to
/// the scalar rule, where a null is unequal to everything, so the
/// two readings of one comparison disagreed.
#[test]
fn a_null_item_compares_false_in_a_predicate_too() {
    assert_eq!(quiet("= 5 @| [@(null) != 1]"), Vec::<String>::new());
    assert_eq!(quiet("= (@(null) != 1) | any"), ["false"]);
    // an item that is no null still decides
    assert_eq!(quiet("= 5 @| [@(null; 2) != 1]"), ["5"]);
    assert_eq!(quiet("= 5 @| [@(null; 1) != 1]"), Vec::<String>::new());
}

/// The `syntax:` library refuses a retired command by the parser's
/// own pointer: it built a command by any name, and a retired one
/// ran. The record's own name is how the tree holds `%(…)`.
#[test]
fn the_syntax_library_refuses_a_retired_command() {
    let e = refused(r#"= 1 | .f(syntax:cmd("project"; q(q(@(1; 2))))) | $.f"#);
    assert!(e.contains("'project(…)' is retired"), "{e}");
    let e = refused(r#"= 1 | .f(syntax:cmd("pagerank")) | $.f"#);
    assert!(e.contains("'@| pagerank' is retired"), "{e}");
    assert_eq!(
        quiet(r#"= 1 | .f(syntax:cmd("upper")) | $.f"#),
        ["q(upper)"]
    );
    // a name that is no command at all is refused where it is built
    // too, in the parser's words (the re-run of the reproductions,
    // 2026-11-24: it was built, and refused only where it was
    // applied, "command 'nosuchcommand' has no implementation")
    let e = refused(r#"= 1 | syntax:cmd("nosuchcommand")"#);
    assert!(
        e.contains("syntax:cmd: 'nosuchcommand' is not a command ('qua man' lists the commands)"),
        "{e}"
    );
    let e = refused(r#"= 1 | syntax:cmd("uper")"#);
    assert!(
        e.contains("syntax:cmd: 'uper' is not a command; the nearest: upper"),
        "{e}"
    );
    let e = refused(r#"= 1 | syntax:node("cmd"; %(name = "nosuch"))"#);
    assert!(e.contains("syntax:node: 'nosuch' is not a command"), "{e}");
    // a library's command, the tree's own names and a command of the
    // aggregation pipe are built as before
    for (built, printed) in [
        (r#"syntax:cmd("graph:pagerank")"#, "q(graph:pagerank)"),
        (r#"syntax:cmd("@")"#, "q(@)"),
        (r#"syntax:cmd("rec")"#, "q(%())"),
        (r#"syntax:node("agg"; %(name = "count"))"#, "q(@| count)"),
    ] {
        assert_eq!(quiet(&format!("= 1 | {built}")), [printed], "{built}");
    }
}

/// The traced door runs as the plain one does: a budget guards a
/// run that asks for provenance, and what the run tells beside its
/// rows is told. Under `--kaiv` a budget did not hold and every
/// warning was lost.
#[test]
fn a_run_that_prints_provenance_keeps_its_budget_and_its_warnings() {
    let f = fixture(
        "kaiv",
        "works.json",
        r#"{"works": [{"title": "Iliad"}, {"title": "Odyssey"}, {"title": "Histories"}]}"#,
    );
    let f = f.to_str().unwrap();
    let plain = qua(&["--budget", "nodes=1", "/works/*::title", f]);
    let traced = qua(&["--kaiv", "--budget", "nodes=1", "/works/*::title", f]);
    assert!(!plain.ok && !traced.ok, "{:?}", traced.out);
    assert!(
        plain.err.contains("the budget allows 1") && traced.err.contains("the budget allows 1"),
        "{}\n{}",
        plain.err,
        traced.err
    );
    let warned = qua(&["--kaiv", "/works/*[1] | %(t = ::title) | :nope", f]);
    assert!(warned.ok, "{}", warned.err);
    assert!(
        warned.err.contains("warning UNKNOWN_FIELD"),
        "{}",
        warned.err
    );
}

/// A number alone in brackets picks where the bracket's ordinal
/// equals it, whatever the number's type (ruling 2026-11-24: "the
/// [$ord = 2.0] expansion should take care of this question"). The
/// bare form is held to the comparison it stands for, in every
/// bracket that picks: at a step, after `@|`, under `$|`, on a value,
/// and through a register. A float was a truth test in all of them,
/// so `[2.0]`, `[4 div 2]` and a register holding either kept
/// everything.
#[test]
fn a_bare_number_picks_as_its_comparison_does() {
    let f = fixture(
        "pick",
        "rows.json",
        r#"{"rows": [{"v": [10, 20, 30]}, {"v": [40, 50, 60]}, {"v": [70, 80, 90]}]}"#,
    );
    let f = f.to_str().unwrap();
    let answer = |q: &str| {
        let r = qua(&[q, f]);
        assert!(r.ok, "{q}: {}", r.err);
        r.out
    };
    let numbers = [
        "1", "2", "3", "9", "0", "2.0", "3.0", "9.0", "0.0", "1.5", "4 div 2", "6 div 4",
    ];
    for n in numbers {
        // at a step: the nodes one origin reached
        assert_eq!(
            answer(&format!("/rows/*/v/*[{n}]::")),
            answer(&format!("/rows/*/v/*[$ord = {n}]::")),
            "[{n}] at a step"
        );
        // after the aggregation pipe: the threads
        assert_eq!(
            answer(&format!("/rows/*/v/* @| [{n}] | ::")),
            answer(&format!("/rows/*/v/* @| [$THREAD = {n}] | ::")),
            "@| [{n}]"
        );
        // under the map pipe: the items, a list either way
        assert_eq!(
            answer(&format!("/rows/* | ::v $| [{n}]")),
            answer(&format!("/rows/* | ::v $| [$ord = {n}]")),
            "$| [{n}]"
        );
        // through a register
        assert_eq!(
            answer(&format!("/rows/* | .n({n}) | /v/*[$.n]::")),
            answer(&format!("/rows/* | .n({n}) | /v/*[$ord = $.n]::")),
            "[$.n] holding {n}"
        );
        // on a value the bare form answers the ITEM where the
        // comparison answers the list of it, and null where that
        // list is empty
        let items: Vec<String> = answer(&format!("/rows/* | ::v | $_[$ord = {n}]"))
            .iter()
            .map(|list| match list.as_str() {
                "@()" => "null".to_string(),
                one => one
                    .trim_start_matches("@(")
                    .trim_end_matches(')')
                    .to_string(),
            })
            .collect();
        assert_eq!(answer(&format!("/rows/* | ::v | $_[{n}]")), items, "v[{n}]");
    }
    // what the forms answer, for three of them
    assert_eq!(answer("/rows/*/v/*[2.0]::"), ["20", "50", "80"]);
    assert_eq!(answer("/rows/*/v/*[1.5]::"), Vec::<String>::new());
    assert_eq!(answer("/rows/* | ::v | $_[4 div 2]"), ["20", "50", "80"]);
    assert_eq!(answer("/rows/* | ::v | $_[1.5]"), ["null", "null", "null"]);
    // a negative number counts from the end, which the comparison
    // has no word for: a whole float as its integer, a fraction
    // nothing
    for (bare, last) in [("-1", true), ("-1.0", true), ("-1.5", false)] {
        let want: Vec<&str> = if last { vec!["30", "60", "90"] } else { vec![] };
        assert_eq!(answer(&format!("/rows/*/v/*[{bare}]::")), want, "[{bare}]");
    }
    // A list is each of its numbers by the same rule (the same day:
    // "the list should work just like a range"), held in a value and
    // written out; a fraction among them picks nothing. A float in a
    // list made the whole list a truth test, and the written list
    // did not parse with one. (The lists here rise: a list answers
    // in the order written, which the comparison has no word for
    // either: `[@(3.0; 1)]` is the third and then the first.)
    assert_eq!(
        answer("/rows/*/v/*[@(3.0; 1)]::"),
        answer("/rows/*/v/*[3; 1]::")
    );
    assert_eq!(
        answer("/rows/*/v/*[@(3.0; 1)]::"),
        ["30", "10", "60", "40", "90", "70"]
    );
    for (list, same) in [
        ("@(1; 3.0)", "$ord <<= @(1; 3)"),
        ("@(1; 2; 3.0)", "$ord <<= @(1; 2; 3)"),
        ("@(1; 1.5)", "$ord = 1"),
        ("1; 3.0", "$ord <<= @(1; 3)"),
        ("1; 2.5", "$ord = 1"),
    ] {
        assert_eq!(
            answer(&format!("/rows/*/v/*[{list}]::")),
            answer(&format!("/rows/*/v/*[{same}]::")),
            "[{list}] at a step"
        );
        assert_eq!(
            answer(&format!("/rows/* | ::v $| [{list}]")),
            answer(&format!("/rows/* | ::v $| [{same}]")),
            "$| [{list}]"
        );
        assert_eq!(
            answer(&format!("/rows/* | ::v | $_[{list}]")),
            answer(&format!("/rows/* | ::v | $_[{same}]")),
            "v[{list}]"
        );
    }
    assert_eq!(
        answer("/rows/*/v/*[@(1; 2; 3.0)]::"),
        answer("/rows/*/v/*[1..3]::")
    );
    assert_eq!(answer("/rows/*/v/* @| [1; 3.0] | ::"), ["10", "30"]);
    assert_eq!(answer("/rows/*/v/* @| [@(1; 3.0)] | ::"), ["10", "30"]);
    // a list that holds anything but numbers is no ordinal list
    assert_eq!(answer("/rows/*/v/*[@(1; \"a\")] @| count"), ["9"]);
    // a value that is no number is the truth test it was
    assert_eq!(answer("/rows/*/v/*[true] @| count"), ["9"]);
    assert_eq!(answer("/rows/*/v/*[\"2\"] @| count"), ["9"]);
    // after the plain pipe a number in brackets is refused with the
    // two spellings it may mean, a float as an integer is
    let r = qua(&["/rows/* | .x(2.0) | [$.x]", f]);
    assert!(!r.ok, "{:?}", r.out);
    assert!(
        r.err.contains("'| [$.x]' holds an ordinal here (2.0)"),
        "{}",
        r.err
    );
}

/// A range of literals and registers in brackets is the ordinals it
/// lists, as the same range held in a register is (found by lang,
/// 2026-11-24): `[1..($.n)]` was taken for a value and judged by its
/// truth, so it kept everything, in every bracket.
#[test]
fn a_computed_range_in_brackets_picks_its_positions() {
    let f = fixture(
        "range",
        "rows.json",
        r#"{"rows": [{"v": [10, 20, 30]}, {"v": [40, 50, 60]}, {"v": [70, 80, 90]}]}"#,
    );
    let f = f.to_str().unwrap();
    let answer = |q: &str| {
        let r = qua(&[q, f]);
        assert!(r.ok, "{q}: {}", r.err);
        r.out
    };
    for (computed, written) in [
        ("/rows/* | .n(2) | /v/*[1..($.n)]::", "/rows/*/v/*[1..2]::"),
        (
            "/rows/* | .n(2) | /v/*[2..($.n + 1)]::",
            "/rows/*/v/*[2..3]::",
        ),
        (
            "/rows/*/v/* | .n(2) @| [1..($.n)] | ::",
            "/rows/*/v/* @| [1..2] | ::",
        ),
        (
            "/rows/* | .n(2) | ::v $| [1..($.n)]",
            "/rows/* | ::v $| [1..2]",
        ),
        (
            "/rows/* | .n(2) | ::v | $_[1..($.n)]",
            "/rows/* | ::v | $_[1..2]",
        ),
        // and the same range held
        (
            "/rows/* | .n(2) | /v/*[1..($.n)]::",
            "/rows/* | .n(2) | .r(1..($.n)) | /v/*[$.r]::",
        ),
    ] {
        assert_eq!(answer(computed), answer(written), "{computed}");
    }
    assert_eq!(
        answer("/rows/* | .n(2) | /v/*[1..($.n)]::"),
        ["10", "20", "40", "50", "70", "80"]
    );
}

/// After the aggregation pipe `first` and `last` hold their operand
/// to a count or a range of ranks (found by lang, 2026-11-24): `@|
/// first("a")` and `@| first(1.5)` took the operand for none, and
/// one thread answered. A count written as an expression is read
/// (ruled the same day: "every operand that takes a number takes an
/// expression"; `@| first($.n)` was the third silent form, and for
/// one pin a refusal).
#[test]
fn first_and_last_hold_their_operand_to_a_count() {
    let f = fixture(
        "rank",
        "rows.json",
        r#"{"rows": [{"v": [10, 20, 30]}, {"v": [40, 50, 60]}]}"#,
    );
    let f = f.to_str().unwrap();
    for (q, what) in [
        (
            "/rows/*/v/* @| first(\"a\") | ::",
            "first: operand 1 must be an integer, not text",
        ),
        (
            "/rows/*/v/* @| first(1.5) | ::",
            "first: operand 1 takes a whole number: 1.5 has a fraction",
        ),
    ] {
        let r = qua(&[q, f]);
        assert!(!r.ok, "{q}: {:?}", r.out);
        assert!(r.err.contains(what), "{q}: {}", r.err);
    }
    let answer = |q: &str| qua(&[q, f]).out;
    assert_eq!(answer("/rows/*/v/* @| first(1 + 1) | ::"), ["10", "20"]);
    assert_eq!(
        answer("/rows/*/v/* | .n(2) @| first($.n) | ::"),
        ["10", "20"]
    );
    assert_eq!(
        answer("/rows/*/v/* | .n(2) @| last($.n) | ::"),
        ["50", "60"]
    );
    // the forms that count are as they were
    let answer = |q: &str| qua(&[q, f]).out;
    assert_eq!(answer("/rows/*/v/* @| first(2) | ::"), ["10", "20"]);
    assert_eq!(answer("/rows/*/v/* @| first(2..3) | ::"), ["20", "30"]);
    assert_eq!(answer("/rows/*/v/* @| first | ::"), ["10"]);
    assert_eq!(answer("/rows/*/v/* @| last(2) | ::"), ["50", "60"]);
}
