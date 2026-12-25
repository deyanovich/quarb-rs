//! `rename(fare = :Fare; cls = :Pclass)` (the user's ruling AS167 of
//! 2026-12-08, "Agreed for the rename command"; the name and the
//! corners lang's, 2026-12-09): the named columns or fields under new
//! names, each in its place with its type, the others as they are.
//!
//! It is the constructor's form, `#(fare = :Fare; …)`, with every
//! column not named passed through in its place. That form renames
//! one column, and with every item named it reads a row of values:
//! the swap and the rename of every column had no spelling.
//!
//! The expectations are what the build prints, read against the
//! specification (the generator is
//! logs/wip-0790/new-tests/gen_two_commands.py).

fn run(args: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout)
            .unwrap()
            .trim_end()
            .to_string(),
        String::from_utf8(out.stderr)
            .unwrap()
            .trim_end()
            .to_string(),
    )
}

/// The answer of an expression that reads no file, and what it tells.
fn answer(query: &str) -> String {
    let (success, out, err) = run(&[query]);
    assert!(success, "{query}: {err}");
    match err.is_empty() {
        true => out,
        false => format!("{out}\n{err}"),
    }
}

/// The refusal a query answers.
fn refusal(query: &str) -> String {
    let (success, _, err) = run(&[query]);
    assert!(!success, "{query} was taken");
    err
}

/// The canonical text of a query.
fn canonical(query: &str) -> String {
    let (success, out, err) = run(&["--expand", query]);
    assert!(success, "{query}: {err}");
    out
}

/// The column keeps its place, its type, its declaration and its part in the index.
#[test]
fn a_column_takes_a_new_name_in_its_place() {
    assert_eq!(
        answer(r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename(c = :a)"#),
        r#"#(@(c; b);
  %(1; 2);
  %(3; 4))"#
    );
    assert_eq!(
        answer(r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename(c = :b)"#),
        r#"#(@(a; c);
  %(1; 2);
  %(3; 4))"#
    );
    assert_eq!(
        answer(r#"= #(@(a; b); %(1; 2); %(3; 4)) @| rename(c = :a)"#),
        r#"#(@(c; b);
  %(1; 2);
  %(3; 4))"#
    );
    assert_eq!(
        answer(r#"= #(@(a<int>; b); %("1"; 2)) | #(-i=:a) | rename(k = :a) | header"#),
        r#"@(:k<int>; :b<*; int>)"#
    );
    assert_eq!(
        answer(r#"= #(@(a<int>; b); %("1"; 2)) | #(-i=:a) | rename(k = :a) | :::index"#),
        r#"@(1)"#
    );
    assert_eq!(
        answer(r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename("new name" = :a) | header"#),
        r#"@(:'new name'<*; int>; :b<*; int>)"#
    );
}

/// A swap, and the rename of every column; the constructor's form with every item named reads a row of values, one row of the columns' lists since a list is a cell.
#[test]
fn the_names_are_applied_at_once() {
    assert_eq!(
        answer(r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename(a = :b; b = :a)"#),
        r#"#(@(b; a);
  %(1; 2);
  %(3; 4))"#
    );
    assert_eq!(
        answer(r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename(x = :a; y = :b)"#),
        r#"#(@(x; y);
  %(1; 2);
  %(3; 4))"#
    );
    assert_eq!(
        answer(r#"= #(@(a; b); %(1; 2); %(3; 4)) | #(x = :a; y = :b)"#),
        r#"#(@(x; y);
  %(@(1; 3); @(2; 4)))"#
    );
}

/// A name it lacks is refused as a column's read is; a clash is refused unless the bearer is renamed in the same call.
#[test]
fn a_table_is_strict() {
    assert_eq!(
        refusal(r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename(c = :z)"#),
        r#"error REFUSED (query): refused: rename: no column 'z' (the columns: a, b)"#
    );
    assert_eq!(
        refusal(r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename(b = :a)"#),
        r#"error REFUSED (query): refused: rename: 'b' is already a column of the table; a name stands once in a header"#
    );
    assert_eq!(
        refusal(r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename(c = :a; d = :a)"#),
        r#"error REFUSED (query): refused: rename: 'a' is renamed twice: it has one name"#
    );
    assert_eq!(
        refusal(r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename(c = :a; c = :b)"#),
        r#"error REFUSED (query): refused: rename: the call gives the name 'c' to two columns; a name stands once in a header"#
    );
}

/// The columns not renamed under their ordinals, as the constructor's form answers.
#[test]
fn a_headerless_table_is_taken() {
    assert_eq!(
        answer(r#"= #(%(1; 2); %(3; 4)) | rename(x = :1)"#),
        r#"#(@(x; "2");
  %(1; 2);
  %(3; 4))"#
    );
    assert_eq!(
        answer(r#"= #(%(1; 2); %(3; 4)) | rename(x = :1) | header"#),
        r#"@(:x<*; int>; :2<*; int>)"#
    );
    assert_eq!(
        answer(r#"= #(%(1; 2); %(3; 4)) | #(x = :1; :2)"#),
        r#"#(@(x; "2");
  %(1; 2);
  %(3; 4))"#
    );
}

/// Under the rule of a field read: UNKNOWN_FIELD where no record read has it, silence on a ragged list.
#[test]
fn a_record_that_lacks_the_field_passes_as_it_is() {
    assert_eq!(
        answer(r#"= %(a = 1; b = 2) | rename(c = :a)"#),
        r#"%(c = 1; b = 2)"#
    );
    assert_eq!(
        answer(r#"= %(a = 1) | rename(c = :z)"#),
        r#"%(a = 1)
warning UNKNOWN_FIELD (:z): no record read here has the field 'z'; the fields there: a"#
    );
    assert_eq!(
        answer(r#"= @(%(a = 1; c = 5); %(b = 2; c = 6)) | rename(x = :a)"#),
        r#"@(%(x = 1; c = 5); %(b = 2; c = 6))"#
    );
    assert_eq!(
        refusal(r#"= %(a = 1; b = 2) | rename(b = :a)"#),
        r#"error REFUSED (query): refused: rename: the record has the field 'b' already; a name stands once in a record"#
    );
    assert_eq!(
        refusal(r#"= @(%(a = 1; c = 5); %(a = 2; c = 6)) | rename(c = :a)"#),
        r#"error REFUSED (query): refused: rename: record 1 has the field 'c' already; a name stands once in a record"#
    );
    assert_eq!(
        answer(r#"= %(a = 1; b = 2) | rename(a = :b; b = :a)"#),
        r#"%(b = 1; a = 2)"#
    );
}

/// A computed right side names the constructor, a trait names map, and an item with no name is none.
#[test]
fn it_renames_and_nothing_more() {
    assert_eq!(
        refusal(r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename(c = :a * 2)"#),
        r#"error REFUSED (query): refused: rename: 'c = :a * 2' computes a value, and rename gives a column a new name: a computed column is the constructor's, #(:*; c = :a * 2)"#
    );
    assert_eq!(
        refusal(r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename(c = 5)"#),
        r#"error REFUSED (query): refused: rename: 'c = 5' gives a value, and rename gives a column a new name: each item gives a column a new name: rename(fare = :Fare; cls = :Pclass)"#
    );
    assert_eq!(
        refusal(r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename(c<int> = :a)"#),
        r#"error REFUSED (query): refused: rename: it gives a column a new name and nothing more: a column's type is declared by map, map(<int>; --to=:c)"#
    );
    assert_eq!(
        refusal(r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename(c = :a<int>)"#),
        r#"error REFUSED (query): refused: rename: it gives a column a new name and nothing more: a column's type is declared by map, map(<int>; --to=:c)"#
    );
    assert_eq!(
        refusal(r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename(:a)"#),
        r#"error REFUSED (query): refused: rename: each item gives a column a new name: rename(fare = :Fare; cls = :Pclass)"#
    );
    assert_eq!(
        refusal(r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename"#),
        r#"error REFUSED (query): refused: rename: each item gives a column a new name: rename(fare = :Fare; cls = :Pclass)"#
    );
    assert_eq!(
        refusal(r#"= 5 | rename(c = :a)"#),
        r#"error REFUSED (query): refused: rename: it takes a table, a record or a list of records, and item 1 of the list is a number"#
    );
}

/// The sigil on the read and none on the name.
#[test]
fn a_list_column_is_read_with_its_sigil() {
    assert_eq!(
        answer(r#"= #(@(t; tags); %("x"; @(1; 2))) | rename(labels = :@tags)"#),
        r#"#(@(t; labels);
  %("x"; @(1; 2)))"#
    );
    assert_eq!(
        answer(r#"= #(@(t; tags); %("x"; @(1; 2))) | rename(labels = :@tags) | header"#),
        r#"@(:t<*; text>; :@labels<*; int>)"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; tags); %("x"; @(1; 2))) | rename(labels = :tags)"#),
        r#"error REFUSED (query): refused: rename: ':tags' reads a column of single values, and 'tags' is a list column: its read takes the list sigil, ':@tags'"#
    );
    assert_eq!(
        refusal(r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename(c = :@a)"#),
        r#"error REFUSED (query): refused: rename: ':@a' reads a list column, and 'a' holds single values: its read is ':a'"#
    );
    assert_eq!(
        answer(r#"= %(tags = @(1; 2)) | rename(labels = :@tags)"#),
        r#"%(labels = @(1; 2))"#
    );
    assert_eq!(
        refusal(r#"= %(y = 5) | rename(year = :@y)"#),
        r#"error REFUSED (query): refused: rename: ':@y' reads a list, and the field 'y' holds a single value: its read is ':y'"#
    );
}

/// The canonical text is the call as it is written, and its own
/// canonical text.
#[test]
fn the_canonical_text_is_the_call_as_written() {
    assert_eq!(
        canonical(r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename(c = :a; d = :b)"#),
        r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename(c = :a; d = :b)"#
    );
    assert_eq!(
        canonical(r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename(c = :a; d = :b)"#),
        r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename(c = :a; d = :b)"#
    );
    assert_eq!(
        canonical(r#"= #(@(a; b); %(1; 2); %(3; 4)) @| rename(c = :a)"#),
        r#"= #(@(a; b); %(1; 2); %(3; 4)) @| rename(c = :a)"#
    );
    assert_eq!(
        canonical(r#"= #(@(a; b); %(1; 2); %(3; 4)) @| rename(c = :a)"#),
        r#"= #(@(a; b); %(1; 2); %(3; 4)) @| rename(c = :a)"#
    );
    assert_eq!(
        canonical(r#"= #(@(t; tags); %("x"; @(1; 2))) | rename(labels = :@tags)"#),
        r#"= #(@(t; tags); %("x"; @(1; 2))) | rename(labels = :@tags)"#
    );
    assert_eq!(
        canonical(r#"= #(@(t; tags); %("x"; @(1; 2))) | rename(labels = :@tags)"#),
        r#"= #(@(t; tags); %("x"; @(1; 2))) | rename(labels = :@tags)"#
    );
    assert_eq!(
        canonical(r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename("new name" = :a)"#),
        r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename("new name" = :a)"#
    );
    assert_eq!(
        canonical(r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename("new name" = :a)"#),
        r#"= #(@(a; b); %(1; 2); %(3; 4)) | rename("new name" = :a)"#
    );
}

/// Two refusals in the words of their own case (the review of
/// 2026-12-17, commands-stdlib B10 and B11). A command written with
/// the part it applies to is refused under its own name over a list,
/// as it is over a table and a record: it was refused under `map`,
/// a command nobody wrote. And a header lifted from a table with no
/// row named its command twice.
#[test]
fn a_refusal_names_the_command_written() {
    for command in [
        "unit(min; --to=:z)",
        "convert(min; --to=:z)",
        "magnitude(--to=:z)",
    ] {
        let name = command.split('(').next().unwrap();
        assert_eq!(
            refusal(&format!("= @(1; 2) | {command}")),
            format!(
                "error REFUSED (query): refused: {name}: --to names columns, and a list has \
                 items: --to=[rows]"
            ),
            "{command}"
        );
    }
    // `map` written keeps its own name
    assert_eq!(
        refusal("= @(1; 2) | map(upper; --to=:z)"),
        "error REFUSED (query): refused: map: --to names columns, and a list has items: \
         --to=[rows]"
    );
    assert_eq!(
        refusal("= @() | row-to-header"),
        "error REFUSED (query): refused: row-to-header: the table has no row to lift"
    );
    // one new name given to two fields of a record
    assert_eq!(
        refusal("= %(a = 1; b = 2) | rename(x = :a; x = :b)"),
        "error REFUSED (query): refused: rename: the call gives the name 'x' to two fields; a \
         name stands once in a record"
    );
}
