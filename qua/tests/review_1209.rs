//! Lang's small finds of 2026-12-09, each read against the spec by
//! lang the same evening (none wanted the user's word).
//!
//! A range as a field's value is the range it is at a head (spec:
//! par:ranges, "a value expression wherever one stands"): the record
//! read `1..5` as the slicing range of a command's operand and held
//! null for it, in silence, where `1..9..2` and `(1..5)` answered
//! their lists in the same place. A range open on one side has no
//! values and is refused when the query is read.
//!
//! A comparison as a list's item, and a slash before the end of an
//! operand, are refused as before, with texts that say what to write.
//!
//! The expectations are what the build prints, read against lang's
//! readings (the generator is
//! logs/wip-0790/new-tests/gen_review_1209.py).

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

/// The answer of a query on a file of `content`, written for the
/// run under a name of this process's and removed after it.
fn answer_on(query: &str, name: &str, content: &str) -> String {
    let dir = std::env::temp_dir().join(format!("quarb-review-1209-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, content).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(&dir)
        .args([query, name])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir(&dir);
    assert!(
        out.status.success(),
        "{query}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let so = String::from_utf8(out.stdout)
        .unwrap()
        .trim_end()
        .to_string();
    let se = String::from_utf8(out.stderr)
        .unwrap()
        .trim_end()
        .to_string();
    match se.is_empty() {
        true => so,
        false => format!("{so}\n{se}"),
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

/// The list, as the range with a stride and the range in parentheses answered already.
#[test]
fn a_range_as_a_field_is_its_list() {
    assert_eq!(answer(r#"= %(a = 1..5)"#), r#"%(a = @(1; 2; 3; 4; 5))"#);
    assert_eq!(answer(r#"= %(a = 1..9..2)"#), r#"%(a = @(1; 3; 5; 7; 9))"#);
    assert_eq!(answer(r#"= %(a = (1..5))"#), r#"%(a = @(1; 2; 3; 4; 5))"#);
    assert_eq!(
        answer(r#"= %(a = 1; b = 2..3)"#),
        r#"%(a = 1; b = @(2; 3))"#
    );
    assert_eq!(answer(r#"= %(a = 5..1)"#), r#"%(a = @(5; 4; 3; 2; 1))"#);
    assert_eq!(
        answer(r#"= @(1..3) | %(a = $_; b = 1..2)"#),
        r#"%(a = @(1; 2; 3); b = @(1; 2))"#
    );
    assert_eq!(
        answer(r#"= #(a = 1..3)"#),
        r#"#(@(a);
  %(@(1; 2; 3)))"#
    );
}

/// The comparison a field takes bare, with a range on its left.
#[test]
fn a_range_opens_a_comparison_in_a_field() {
    assert_eq!(answer(r#"= %(a = 1..5 <<= 1..9)"#), r#"%(a = true)"#);
    assert_eq!(answer(r#"= %(a = 1..5 == 3)"#), r#"%(a = true)"#);
    assert_eq!(answer(r#"= %(a = 5 <<= 1..9)"#), r#"%(a = true)"#);
}

/// The bound in parentheses, as at a head.
#[test]
fn a_range_to_a_computed_end_in_a_field() {
    assert_eq!(answer(r#"= %(a = 1..(2 + 1))"#), r#"%(a = @(1; 2; 3))"#);
    assert_eq!(answer(r#"= 3 | %(a = 1..($_))"#), r#"%(a = @(1; 2; 3))"#);
}

/// The pipe's reading of the field is untouched.
#[test]
fn a_body_that_begins_with_a_range_is_read_as_before() {
    assert_eq!(answer(r#"= %(a = 1..5 @| count)"#), r#"%(a = 5)"#);
    assert_eq!(
        answer(r#"= %(a = 1..5 | count)"#),
        r#"%(a = @(1; 1; 1; 1; 1))
warning NOT_A_LIST (pipeline): 'count' takes a list: after the plain pipe it was handed a lone value 5 times (the first: 1) and read each as a list of one; the threads together are read after the aggregation pipe, '@| count', and a list is handed to it as the topic, '::tags | count'. Spell it another way: qua man NOT_A_LIST"#
    );
}

/// The open range that is legitimate.
#[test]
fn a_slicing_range_stays_a_commands_operand() {
    assert_eq!(
        answer(r#"= "abcdef" | %(a = substr(2..4))"#),
        r#"%(a = "bcd")"#
    );
    assert_eq!(
        answer(r#"= "abcdef" | %(a = substr(2..))"#),
        r#"%(a = "bcdef")"#
    );
    assert_eq!(
        answer(r#"= "abcdef" | %(a = substr(..3))"#),
        r#"%(a = "abc")"#
    );
    assert_eq!(
        answer(r#"= @(1; 2; 3) | %(a = $_[2..])"#),
        r#"%(a = @(2; 3))"#
    );
}

/// Refused when the query is read, where it answered null in silence.
#[test]
fn a_range_open_on_one_side_is_no_fields_value() {
    assert_eq!(
        refusal(r#"= %(a = ..5)"#),
        r#"error SYNTAX (query): parse error: a range open on one side stands in brackets, where it names a side of what they pick from ('[..3]', '[2..]'); a range of values has both bounds (at character 9)"#
    );
    assert_eq!(
        refusal(r#"= %(a = 2..)"#),
        r#"error SYNTAX (query): parse error: a range open on one side stands in brackets, where it names a side of what they pick from ('[..3]', '[2..]'); a range of values has both bounds (at character 9)"#
    );
    assert_eq!(
        refusal(r#"= %(a = 1; b = ..5)"#),
        r#"error SYNTAX (query): parse error: a range open on one side stands in brackets, where it names a side of what they pick from ('[..3]', '[2..]'); a range of values has both bounds (at character 16)"#
    );
}

/// The item takes what it took; the text says what to write.
#[test]
fn a_comparison_as_a_lists_item_names_its_parentheses() {
    assert_eq!(
        refusal(r#"= @(1 < 2; 3 > 4)"#),
        r#"error SYNTAX (query): parse error: a comparison as a list's item stands in its own parentheses: @((a < b); c) (at character 7)"#
    );
    assert_eq!(
        refusal(r#"= @(1; 2 < 3)"#),
        r#"error SYNTAX (query): parse error: a comparison as a list's item stands in its own parentheses: @((a < b); c) (at character 10)"#
    );
    assert_eq!(
        refusal(r#"= 3 | @($_ < 2; 1)"#),
        r#"error SYNTAX (query): parse error: a comparison as a list's item stands in its own parentheses: @((a < b); c) (at character 12)"#
    );
    assert_eq!(answer(r#"= @((1 < 2); (3 > 4))"#), r#"@(true; false)"#);
    assert_eq!(
        refusal(r#"= @(1 2)"#),
        r#"error SYNTAX (query): parse error: a list literal separates its items with ';': @(a; b) (at character 7)"#
    );
}

/// A path does not end in one, and the pattern has parentheses of its own.
#[test]
fn a_slash_before_the_end_of_an_operand() {
    assert_eq!(
        refusal(r#"= "a,b" | split(/b/)"#),
        r#"error SYNTAX (query): parse error: a path does not end in a slash, and a regular expression is written with its own parentheses, '(/b/)', where a pattern is taken (at character 20)"#
    );
    assert_eq!(
        refusal(r#"= "a,b" | replace(/b/; "c")"#),
        r#"error SYNTAX (query): parse error: a path does not end in a slash, and a regular expression is written with its own parentheses, '(/b/)', where a pattern is taken (at character 24)"#
    );
    assert_eq!(
        answer(r#"= "a,b" | split(",")"#),
        r#"a
b"#
    );
}

/// The neighbours of the field's: the list held the text "..5" in silence, and the head was refused with the push's words; the slicing operand and the brackets keep theirs.
#[test]
fn an_open_range_is_no_value_in_a_list_or_at_a_head() {
    assert_eq!(
        refusal(r#"= @(..5)"#),
        r#"error SYNTAX (query): parse error: a range open on one side stands in brackets, where it names a side of what they pick from ('[..3]', '[2..]'); a range of values has both bounds (at character 5)"#
    );
    assert_eq!(
        refusal(r#"= @(1; ..5)"#),
        r#"error SYNTAX (query): parse error: a range open on one side stands in brackets, where it names a side of what they pick from ('[..3]', '[2..]'); a range of values has both bounds (at character 8)"#
    );
    assert_eq!(
        refusal(r#"= ..5"#),
        r#"error SYNTAX (query): parse error: a range open on one side stands in brackets, where it names a side of what they pick from ('[..3]', '[2..]'); a range of values has both bounds (at character 3)"#
    );
    assert_eq!(
        refusal(r#"= 1 | ..5"#),
        r#"error SYNTAX (query): parse error: a range open on one side stands in brackets, where it names a side of what they pick from ('[..3]', '[2..]'); a range of values has both bounds (at character 7)"#
    );
    assert_eq!(answer(r#"= "abcdef" | substr(..3)"#), r#"abc"#);
    assert_eq!(answer(r#"= @(1; 2; 3; 4) | $_[..2]"#), r#"@(1; 2)"#);
    assert_eq!(answer(r#"= @(1; 2; 3) | .x | $.x"#), r#"@(1; 2; 3)"#);
}

/// It follows the rule of every place a projector names a column; the header's declaration over raw rows keeps taking a single value for a list of one.
#[test]
fn the_cast_option_names_a_column_by_its_projector() {
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:*; -c=:@m<float>)"#
        ),
        r#"#(@(t; m; y);
  %("a"; @(1.0; 2.0); 1851);
  %("b"; @(3.0); 1869))"#
    );
    assert_eq!(
        refusal(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:*; -c=:m<float>)"#
        ),
        r#"error REFUSED (query): refused: '-c=:m<float>' names a column of single values, and 'm' is a list column: it is written with the list sigil, '-c=:@m<float>'"#
    );
    assert_eq!(
        refusal(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:*; -c=:@y<float>)"#
        ),
        r#"error REFUSED (query): refused: '-c=:@y<float>' names a list column, and 'y' holds single values: it is written '-c=:y<float>'"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(:*; -c=:y<float>)"#
        ),
        r#"#(@(t; m; y);
  %("a"; @(1; 2); 1851.0);
  %("b"; @(3); 1869.0))"#
    );
    assert_eq!(
        answer(
            r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | #(--header=@(:t; :@m; :@y<float>))"#
        ),
        r#"#(@(t; m; y);
  %("a"; @(1; 2); @(1851.0));
  %("b"; @(3); @(1869.0)))"#
    );
}

/// Melt's identifiers, autocast and clean; a list column named is passed as it is.
#[test]
fn the_commands_that_name_columns_take_the_sigil() {
    assert_eq!(
        answer(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | melt(:t; :@m)"#),
        r#"#(@(t; m; variable; value);
  %("a"; @(1; 2); "y"; 1851);
  %("b"; @(3); "y"; 1869))"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | melt(:t; :m)"#),
        r#"error REFUSED (query): refused: melt: ':m' names a column of single values, and 'm' is a list column: it is written with the list sigil, ':@m'"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | melt(:@t; :@m)"#),
        r#"error REFUSED (query): refused: melt: ':@t' names a list column, and 't' holds single values: it is written ':t'"#
    );
    assert_eq!(
        answer(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | melt(@(:t; :@m))"#),
        r#"#(@(t; m; variable; value);
  %("a"; @(1; 2); "y"; 1851);
  %("b"; @(3); "y"; 1869))"#
    );
    assert_eq!(
        answer(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | autocast(:@m)"#),
        r#"#(@(t; m; y);
  %("a"; @(1; 2); 1851);
  %("b"; @(3); 1869))"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | autocast(:m)"#),
        r#"error REFUSED (query): refused: autocast: ':m' names a column of single values, and 'm' is a list column: it is written with the list sigil, ':@m'"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | autocast(:@y)"#),
        r#"error REFUSED (query): refused: autocast: ':@y' names a list column, and 'y' holds single values: it is written ':y'"#
    );
    assert_eq!(
        answer(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | clean(:@m)"#),
        r#"#(@(t; m; y);
  %("a"; @(1; 2); 1851);
  %("b"; @(3); 1869))"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | clean(:m)"#),
        r#"error REFUSED (query): refused: clean: ':m' names a column of single values, and 'm' is a list column: it is written with the list sigil, ':@m'"#
    );
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | clean(:@t)"#),
        r#"error REFUSED (query): refused: clean: ':@t' names a list column, and 't' holds single values: it is written ':t'"#
    );
}

/// A list column among melted columns of single values is refused by its name, with what to write; alone it is the value.
#[test]
fn melt_gathers_single_values_or_lists() {
    assert_eq!(
        refusal(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | melt(:t)"#),
        r#"error REFUSED (query): refused: melt: the melted columns are gathered into one column of single values, and 'm' is a list column: name it among the identifiers, 'melt(…; :@m)', or leave it out before, '#(:*; -:@m)'"#
    );
    assert_eq!(
        answer(r#"= #(@(t; m; y); %("a"; @(1; 2); 1851); %("b"; @(3); 1869)) | melt(:t; :y)"#),
        r#"#(@(t; y; variable; value);
  %("a"; 1851; "m"; @(1; 2));
  %("b"; 1869; "m"; @(3)))"#
    );
}

/// As the bare and the typed items do (it was refused: no column '2', the columns none).
#[test]
fn a_computed_item_reads_a_headerless_table_by_ordinal() {
    assert_eq!(
        answer(r#"= #(%("a"; 1); %("b"; 2)) | #(:1; x = :2 * 2)"#),
        r#"#(@("1"; x);
  %("a"; 2);
  %("b"; 4))"#
    );
    assert_eq!(
        refusal(r#"= #(%("a"; 1); %("b"; 2)) | #(:1; x = :3 * 2)"#),
        r#"error REFUSED (query): refused: no column '3' (the columns: 1, 2)"#
    );
    assert_eq!(
        answer(r#"= #(%("a"; @(1; 2)); %("b"; @(3))) | #(:1; n = :@2 | count)"#),
        r#"#(@("1"; n);
  %("a"; 2);
  %("b"; 1))"#
    );
    assert_eq!(
        answer(r#"= #(%("a"; 1); %("b"; 2)) | #(:1; :2<float>)"#),
        r#"#(@("1"; "2");
  %("a"; 1.0);
  %("b"; 2.0))"#
    );
}

/// The user's ruling AS233 of 2026-12-10, (c), every null: a command whose input is a list answers null where the list is missing, and no warning is raised (a null was read as a list of one null: count answered 1, any false, frequencies the empty list).
#[test]
fn a_null_topic_is_no_lone_value() {
    assert_eq!(answer(r#"= null | count"#), r#"null"#);
    assert_eq!(answer(r#"= null | count(-v)"#), r#"null"#);
    assert_eq!(answer(r#"= null | count(-n)"#), r#"null"#);
    assert_eq!(answer(r#"= null | nulls"#), r#"null"#);
    assert_eq!(answer(r#"= null | any"#), r#"null"#);
    assert_eq!(answer(r#"= null | all"#), r#"null"#);
    assert_eq!(answer(r#"= null | sum"#), r#"null"#);
    assert_eq!(answer(r#"= null | max"#), r#"null"#);
    assert_eq!(answer(r#"= null | mean"#), r#"null"#);
    assert_eq!(answer(r#"= null | sort"#), r#"null"#);
    assert_eq!(answer(r#"= null | unique"#), r#"null"#);
    assert_eq!(answer(r#"= null | first"#), r#"null"#);
    assert_eq!(answer(r#"= null | last"#), r#"null"#);
    assert_eq!(answer(r#"= null | join("+")"#), r#"null"#);
    assert_eq!(answer(r#"= null | reverse"#), r#"null"#);
    assert_eq!(answer(r#"= null | sample(1)"#), r#"null"#);
    assert_eq!(answer(r#"= null | frequencies"#), r#"null"#);
    assert_eq!(answer(r#"= null | bigrams"#), r#"null"#);
    assert_eq!(answer(r#"= null | sort_by(:a)"#), r#"null"#);
    assert_eq!(answer(r#"= null | top(1; :a)"#), r#"null"#);
    assert_eq!(answer(r#"= null | corr(:a; :b)"#), r#"null"#);
    assert_eq!(answer(r#"= count(null)"#), r#"null"#);
    assert_eq!(answer(r#"= null | sort | count"#), r#"null"#);
    assert_eq!(answer(r#"= null | count | default(0)"#), r#"0"#);
    assert_eq!(
        answer(
            r#"= #(@(t; m); %("a"; @(2; 1)); %("b"; null); %("c"; @())) | #(:t; n = :@m | count; s = :@m | sort | first)"#
        ),
        r#"#(@(t; n; s);
  %("a"; 2; 1);
  %("b"; null; null);
  %("c"; 0; null))"#
    );
    assert_eq!(
        answer(r#"= #(@(t; y); %("a"; 1851); %("b"; null)) | #(:t; n = :y | count)"#),
        r#"#(@(t; n);
  %("a"; 1);
  %("b"; null))
warning NOT_A_LIST (pipeline): 'count' takes a list: after the plain pipe it was handed a lone value (1851) and read it as a list of one; the threads together are read after the aggregation pipe, '@| count', and a list is handed to it as the topic, '::tags | count'. Spell it another way: qua man NOT_A_LIST"#
    );
    assert_eq!(
        answer_on(
            r#"/books/* | ::tags | count"#,
            r#"books.json"#,
            r#"{"books": [{"title": "Iliad", "tags": ["epic", "verse"]}, {"title": "Emma", "tags": null}, {"title": "Hamlet"}]}"#
        ),
        r#"2
null
null"#
    );
    assert_eq!(
        answer_on(
            r#"/books/* | ::tags | sort | count"#,
            r#"books.json"#,
            r#"{"books": [{"title": "Iliad", "tags": ["epic", "verse"]}, {"title": "Emma", "tags": null}, {"title": "Hamlet"}]}"#
        ),
        r#"2
null
null"#
    );
    assert_eq!(
        answer_on(
            r#"/books/* | %(t = ::title; n = ::tags | count | default(0))"#,
            r#"books.json"#,
            r#"{"books": [{"title": "Iliad", "tags": ["epic", "verse"]}, {"title": "Emma", "tags": null}, {"title": "Hamlet"}]}"#
        ),
        r#"%(t = "Iliad"; n = 2)
%(t = "Emma"; n = 0)
%(t = "Hamlet"; n = 0)"#
    );
}

/// The item is the command's topic there, and the rule is every null (lang's reading of the ruling; it counted 1); an item that is no null keeps its answer, in silence as that pipe is.
#[test]
fn a_null_item_under_the_map_pipe_answers_null() {
    assert_eq!(answer(r#"= @(@(1; 2); null) $| count"#), r#"@(2; null)"#);
    assert_eq!(
        answer(r#"= @(@(1; 2); null; 5) $| count"#),
        r#"@(2; null; 1)"#
    );
    assert_eq!(
        answer(r#"= @(@(2; 1); null) $| sort"#),
        r#"@(@(1; 2); null)"#
    );
}

/// A lone value that is no null keeps its reading and its warning; under the aggregation pipe a null topic is one of the topics the command is handed.
#[test]
fn a_lone_value_and_the_aggregation_pipe_are_as_they_were() {
    assert_eq!(
        answer(r#"= 5 | count"#),
        r#"1
warning NOT_A_LIST (pipeline): 'count' takes a list: after the plain pipe it was handed a lone value (5) and read it as a list of one; the threads together are read after the aggregation pipe, '@| count', and a list is handed to it as the topic, '::tags | count'. Spell it another way: qua man NOT_A_LIST"#
    );
    assert_eq!(answer(r#"= null @| count"#), r#"1"#);
    assert_eq!(answer(r#"= @(null) | count"#), r#"1"#);
    assert_eq!(answer(r#"= @(1; null; 3) | count"#), r#"3"#);
    assert_eq!(answer(r#"= @() | count"#), r#"0"#);
}

/// The user's rulings AS235 and AS228 of 2026-12-10: written where a value stands it is refused when the query is read, the refusal naming the places that take it and the two spellings that take its place; alone in a bracket it was true of every item, in silence.
#[test]
fn a_regex_literal_is_a_pattern_and_no_value() {
    assert_eq!(
        refusal(r#"= (/x/i)"#),
        r#"error SYNTAX (query): parse error: '(/x/i)': a regex literal is a pattern and no value: it stands after '==' and '!==', as a step's name, as an arm of the switch and as the operand of captures; a test is named as a quarq, '.t(q(== (/x/i)))' applied as '[&$.t]', and a pattern kept as data is a text, compared with '==' where it is read back (at character 3)"#
    );
    assert_eq!(
        refusal(r#"= %(p = (/x/i))"#),
        r#"error SYNTAX (query): parse error: '(/x/i)': a regex literal is a pattern and no value: it stands after '==' and '!==', as a step's name, as an arm of the switch and as the operand of captures; a test is named as a quarq, '.t(q(== (/x/i)))' applied as '[&$.t]', and a pattern kept as data is a text, compared with '==' where it is read back (at character 9)"#
    );
    assert_eq!(
        refusal(r#"= @((/a/); (/b/m))"#),
        r#"error SYNTAX (query): parse error: '(/a/)': a regex literal is a pattern and no value: it stands after '==' and '!==', as a step's name, as an arm of the switch and as the operand of captures; a test is named as a quarq, '.t(q(== (/a/)))' applied as '[&$.t]', and a pattern kept as data is a text, compared with '==' where it is read back (at character 5)"#
    );
    assert_eq!(
        refusal(r#"= "see ${(/x/i)}""#),
        r#"error SYNTAX (query): parse error: in '${(/x/i)}': parse error: '(/x/i)': a regex literal is a pattern and no value: it stands after '==' and '!==', as a step's name, as an arm of the switch and as the operand of captures; a test is named as a quarq, '.t(q(== (/x/i)))' applied as '[&$.t]', and a pattern kept as data is a text, compared with '==' where it is read back (at character 3)"#
    );
    assert_eq!(
        refusal(r#"= (/x/) ++ "y""#),
        r#"error SYNTAX (query): parse error: '(/x/)': a regex literal is a pattern and no value: it stands after '==' and '!==', as a step's name, as an arm of the switch and as the operand of captures; a test is named as a quarq, '.t(q(== (/x/)))' applied as '[&$.t]', and a pattern kept as data is a text, compared with '==' where it is read back (at character 3)"#
    );
    assert_eq!(
        refusal(r#"= "aXb" | .p((/x/i)) | $.p"#),
        r#"error SYNTAX (query): parse error: '(/x/i)': a regex literal is a pattern and no value: it stands after '==' and '!==', as a step's name, as an arm of the switch and as the operand of captures; a test is named as a quarq, '.t(q(== (/x/i)))' applied as '[&$.t]', and a pattern kept as data is a text, compared with '==' where it is read back (at character 14)"#
    );
    assert_eq!(
        refusal(r#"= @("Abc"; "bcd") | [(/^a/i)]"#),
        r#"error SYNTAX (query): parse error: '[(/^a/i)]': a regex literal is a pattern and no value: it stands after '==' and '!==', as a step's name, as an arm of the switch and as the operand of captures; the comparison that was meant is '[== (/^a/i)]' (at character 22)"#
    );
    assert_eq!(
        refusal(r#"= "Abc" | q((/x/i))"#),
        r#"error SYNTAX (query): parse error: expected a command name after '|' (at character 19)"#
    );
}

/// The refusal names what the command takes there, the operand by its name in the synopsis (split took the literal's source for the separator's text).
#[test]
fn a_regex_literal_is_no_operand_but_of_captures() {
    assert_eq!(
        refusal(r#"= "aXbxc" | split((/x/i))"#),
        r#"error SYNTAX (query): parse error: 'split((/x/i))': a regex literal is a pattern and no value, and split takes 'sep' there, a value: write the text it is to take, in quotes; the literal stands after '==' and '!==', as a step's name, as an arm of the switch and as the operand of captures (at character 19)"#
    );
    assert_eq!(
        refusal(r#"= "ab" | pad(6; (/x/))"#),
        r#"error SYNTAX (query): parse error: 'pad(…; (/x/))': a regex literal is a pattern and no value, and pad takes 'fill' there, a value: write the text it is to take, in quotes; the literal stands after '==' and '!==', as a step's name, as an arm of the switch and as the operand of captures (at character 17)"#
    );
    assert_eq!(
        refusal(r#"= "a" | default((/x/))"#),
        r#"error SYNTAX (query): parse error: 'default((/x/))': a regex literal is a pattern and no value, and default takes 'v' there, a value: write the text it is to take, in quotes; the literal stands after '==' and '!==', as a step's name, as an arm of the switch and as the operand of captures (at character 17)"#
    );
    assert_eq!(
        refusal(r#"= "kitten" | levenshtein((/sitting/))"#),
        r#"error SYNTAX (query): parse error: 'levenshtein((/sitting/))': a regex literal is a pattern and no value, and levenshtein takes 'other' there, a value: write the text it is to take, in quotes; the literal stands after '==' and '!==', as a step's name, as an arm of the switch and as the operand of captures (at character 26)"#
    );
    assert_eq!(
        answer(r#"= "ab12" | captures((/(?<w>[a-z]+)/))"#),
        r#"%(w = "ab")"#
    );
}

/// After == and !==, wherever the comparison is written, as a step's name, in a switch's arm; a test is named as a quarq and a pattern kept as data is a text.
#[test]
fn a_regex_literal_stands_where_a_pattern_does() {
    assert_eq!(answer(r#"= "Abc" | == (/^a/i)"#), r#"true"#);
    assert_eq!(
        answer(r#"= @("Abc"; "bcd") $| == (/^a/i)"#),
        r#"@(true; false)"#
    );
    assert_eq!(
        answer(r#"= @("Abc"; "bcd") | ... | [== (/^a/i)]"#),
        r#"Abc"#
    );
    assert_eq!(
        answer(r#"= @("Abc"; "bcd") | ... | [!== (/^a/i)]"#),
        r#"bcd"#
    );
    assert_eq!(
        answer(r#"= "Abc" | %(m = $_ == (/^a/i))"#),
        r#"%(m = true)"#
    );
    assert_eq!(
        answer(r#"= "abc" | ($_ ?= (/^a/) ? "A" : "other")"#),
        r#"A"#
    );
    assert_eq!(
        answer(r#"= @("Abc"; "bcd") | .t(q(== (/^a/i))) | ... | [&$.t]"#),
        r#"Abc"#
    );
    assert_eq!(answer(r#"= "Abc" | .p("(?i)^a") | [$_ == $.p]"#), r#"Abc"#);
    assert_eq!(
        answer_on(
            r#"/books/*/(/^t/ || /^x/)"#,
            r#"books.json"#,
            r#"{"books": [{"title": "Iliad", "tags": ["epic", "verse"]}, {"title": "Emma", "tags": null}, {"title": "Hamlet"}]}"#
        ),
        r#"/books/1/title
/books/1/tags
/books/2/title
/books/2/tags
/books/3/title"#
    );
    assert_eq!(answer(r#"= "a,b" | s/,/;/"#), r#"a;b"#);
}

/// The user's ruling AS237 of 2026-12-10: the mapping a merge key names, or each mapping of the list it names, the earlier winning, gives its keys to the mapping that holds the key, whose own keys win; a << over a scalar stays the key it is (the key was read as a key named <<, the merged mapping its value).
#[test]
fn yamls_merge_key_is_merged() {
    assert_eq!(
        answer_on(
            r#"/books/* | %"#,
            r#"merge.yaml"#,
            r#"base: &b
  author: Homer
  lang: grc
books:
  - <<: *b
    title: Iliad
  - <<: *b
    title: Odyssey
    lang: en
  - title: Emma
    "<<": plain
"#
        ),
        r#"%(title = "Iliad"; author = "Homer"; lang = "grc")
%(title = "Odyssey"; lang = "en"; author = "Homer")
%(title = "Emma"; "<<" = "plain")"#
    );
    assert_eq!(
        answer_on(
            r#"/books/1::author"#,
            r#"merge.yaml"#,
            r#"base: &b
  author: Homer
  lang: grc
books:
  - <<: *b
    title: Iliad
  - <<: *b
    title: Odyssey
    lang: en
  - title: Emma
    "<<": plain
"#
        ),
        r#"Homer"#
    );
    assert_eq!(
        answer_on(
            r#"/books/2::lang"#,
            r#"merge.yaml"#,
            r#"base: &b
  author: Homer
  lang: grc
books:
  - <<: *b
    title: Iliad
  - <<: *b
    title: Odyssey
    lang: en
  - title: Emma
    "<<": plain
"#
        ),
        r#"en"#
    );
    assert_eq!(
        answer_on(
            r#"/c | %"#,
            r#"merge.yaml"#,
            r#"a: &a {x: 1, y: 2}
b: &b {y: 3, z: 4}
c:
  <<: [*a, *b]
  z: 9
"#
        ),
        r#"%(z = 9; x = 1; y = 2)"#
    );
    assert_eq!(
        answer_on(
            r#"/c/*"#,
            r#"merge.yaml"#,
            r#"a: &a {x: 1, y: 2}
b: &b {y: 3, z: 4}
c:
  <<: [*a, *b]
  z: 9
"#
        ),
        r#"/c/z
/c/x
/c/y"#
    );
}

/// A merge key whose source has a merge key of its own takes what that source is after its own merge: an alias is a copy of what its anchor was written as, and the source's `<<` came over as a key (found re-reading the mend, 2026-12-10).
#[test]
fn a_merged_mapping_that_merges_is_merged_first() {
    assert_eq!(
        answer_on(
            r#"/epic | %"#,
            r#"chain.yaml"#,
            r#"base: &b
  room: east
mid: &m
  <<: *b
  shelf: 2
epic:
  <<: *m
  scrolls: 3
lyric:
  <<: [*m, *b]
  scrolls: 1
"#
        ),
        r#"%(scrolls = 3; shelf = 2; room = "east")"#
    );
    assert_eq!(
        answer_on(
            r#"/epic/*"#,
            r#"chain.yaml"#,
            r#"base: &b
  room: east
mid: &m
  <<: *b
  shelf: 2
epic:
  <<: *m
  scrolls: 3
lyric:
  <<: [*m, *b]
  scrolls: 1
"#
        ),
        r#"/epic/scrolls
/epic/shelf
/epic/room"#
    );
    assert_eq!(
        answer_on(
            r#"/lyric | %"#,
            r#"chain.yaml"#,
            r#"base: &b
  room: east
mid: &m
  <<: *b
  shelf: 2
epic:
  <<: *m
  scrolls: 3
lyric:
  <<: [*m, *b]
  scrolls: 1
"#
        ),
        r#"%(scrolls = 1; shelf = 2; room = "east")"#
    );
    assert_eq!(
        answer_on(
            r#"/mid | %"#,
            r#"chain.yaml"#,
            r#"base: &b
  room: east
mid: &m
  <<: *b
  shelf: 2
epic:
  <<: *m
  scrolls: 3
lyric:
  <<: [*m, *b]
  scrolls: 1
"#
        ),
        r#"%(shelf = 2; room = "east")"#
    );
}

/// Every command whose input is a list answers null to a null topic
/// after the plain pipe and tells nothing (ruling AS233, (c)): the
/// registry's own list of them, each with the operands it wants.
#[test]
fn every_list_command_answers_null_to_a_null_topic() {
    for call in [
        r#"count"#,
        r#"sum"#,
        r#"any"#,
        r#"all"#,
        r#"prod"#,
        r#"min"#,
        r#"max"#,
        r#"mean"#,
        r#"describe"#,
        r#"nulls"#,
        r#"median"#,
        r#"percentile"#,
        r#"std"#,
        r#"var"#,
        r#"entropy"#,
        r#"ttr"#,
        r#"hapax"#,
        r#"skipgrams"#,
        r#"jaccard"#,
        r#"yule_k"#,
        r#"mtld"#,
        r#"bigrams"#,
        r#"trigrams"#,
        r#"frequencies"#,
        r#"bins"#,
        r#"histogram"#,
        r#"combinations"#,
        r#"permutations"#,
        r#"pairs"#,
        r#"sample"#,
        r#"shuffle"#,
        r#"triples"#,
        r#"sort"#,
        r#"unique"#,
        r#"reverse"#,
        r#"first"#,
        r#"last"#,
        r#"join"#,
        r#"corr(:a; :b)"#,
        r#"spearman(:a; :b)"#,
        r#"cosine(:a; :b)"#,
        r#"delta(:a; :b)"#,
        r#"dp(:a; :b)"#,
        r#"kappa(:a; :b)"#,
        r#"precision(:a; :b)"#,
        r#"recall(:a; :b)"#,
        r#"f1(:a; :b)"#,
        r#"sort_by(:a)"#,
        r#"unique_by(:a)"#,
        r#"min_by(:a)"#,
        r#"max_by(:a)"#,
        r#"top(1; :a)"#,
        r#"bottom(1; :a)"#,
    ] {
        assert_eq!(answer(&format!("= null | {call}")), "null", "{call}");
    }
}

/// A field's range prints as a range, and the canonical text is its
/// own: the list and the range in parentheses are one tree now.
#[test]
fn a_fields_range_prints_as_a_range() {
    assert_eq!(canonical(r#"= %(a = 1..5)"#), r#"= ($_ | %(a = 1..5))"#);
    assert_eq!(
        canonical(r#"= ($_ | %(a = 1..5))"#),
        r#"= ($_ | %(a = 1..5))"#
    );
    assert_eq!(canonical(r#"= %(a = (1..5))"#), r#"= ($_ | %(a = 1..5))"#);
    assert_eq!(
        canonical(r#"= ($_ | %(a = 1..5))"#),
        r#"= ($_ | %(a = 1..5))"#
    );
    assert_eq!(
        canonical(r#"= %(a = 1..5 <<= 1..9)"#),
        r#"= ($_ | %(a = (1..5 <<= 1..9)))"#
    );
    assert_eq!(
        canonical(r#"= ($_ | %(a = (1..5 <<= 1..9)))"#),
        r#"= ($_ | %(a = (1..5 <<= 1..9)))"#
    );
    assert_eq!(
        canonical(r#"= 3 | %(a = 1..($_))"#),
        r#"= 3 | %(a = 1..($_))"#
    );
    assert_eq!(
        canonical(r#"= 3 | %(a = 1..($_))"#),
        r#"= 3 | %(a = 1..($_))"#
    );
}
