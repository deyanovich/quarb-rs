//! `captures((/(?<w>[a-z]+)(?<n>\d+)/))` (the user's ruling AS165 of
//! 2026-12-08, "agreed", for pandas' str.extract; the name and the
//! corners lang's, 2026-12-09): the named groups of the pattern's
//! first match in the text, as a record.
//!
//! It is the record `%+` answers after a filter, with no filter and
//! nothing bound. A group that took no part is the empty text; where
//! the text does not match, the record has the pattern's names with
//! null in each, so that rows gathered into a table keep one shape.
//! The pattern is the regex literal in its one spelling, or a text
//! read from the data.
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

/// A group that took no part is the empty text; the first match alone.
#[test]
fn the_named_groups_of_the_first_match_are_a_record() {
    assert_eq!(
        answer(r#"= "ab12" | captures((/(?<w>[a-z]+)(?<n>\d+)/))"#),
        r#"%(w = "ab"; n = "12")"#
    );
    assert_eq!(
        answer(r#"= "ab" | captures((/(?<w>[a-z]+)(?<n>\d+)?/))"#),
        r#"%(w = "ab"; n = "")"#
    );
    assert_eq!(
        answer(r#"= "ab12cd34" | captures((/(?<w>[a-z]+)(?<n>\d+)/))"#),
        r#"%(w = "ab"; n = "12")"#
    );
    assert_eq!(
        answer(r#"= "AB12" | captures((/(?<w>[a-z]+)/i))"#),
        r#"%(w = "AB")"#
    );
    assert_eq!(
        answer(r#"= "a/b" | captures((/(?<l>[a-z])\/(?<r>[a-z])/))"#),
        r#"%(l = "a"; r = "b")"#
    );
    assert_eq!(
        answer(r#"= 2024 | captures((/(?<y>\d{2})(?<r>\d+)/))"#),
        r#"%(y = "20"; r = "24")"#
    );
}

/// So that rows gathered into a table keep one shape.
#[test]
fn a_text_that_does_not_match_keeps_the_names_with_null() {
    assert_eq!(
        answer(r#"= "12" | captures((/(?<w>[a-z]+)(?<n>\d+)/))"#),
        r#"%(w = null; n = null)"#
    );
    assert_eq!(
        answer(r#"= @("ab12"; "zz"; "c3") | captures((/(?<w>[a-z]+)(?<n>\d+)/))"#),
        r#"@%(@(w; n); %("ab"; "12"); %(null; null); %("c"; "3"))"#
    );
    assert_eq!(
        answer(r#"= @("ab12"; "zz"; "c3") | captures((/(?<w>[a-z]+)(?<n>\d+)/)) | #"#),
        r#"#(@(w; n);
  %("ab"; 12);
  %(null; null);
  %("c"; 3))"#
    );
    assert_eq!(answer(r#"= null | captures((/(?<w>a)/))"#), r#"null"#);
}

/// The thread's captures stay as they were.
#[test]
fn it_binds_nothing() {
    assert_eq!(
        answer(r#"= "ab12" | captures((/(?<w>[a-z]+)/)) | %+"#),
        r#"%()"#
    );
    assert_eq!(
        answer(r#"= "ab12" | [== (/(?<d>\d+)/)] | .g(captures((/(?<w>[a-z]+)/))) | %+"#),
        r#"%(d = "12")"#
    );
    assert_eq!(
        answer(r#"= "ab12" | .g(captures((/(?<w>[a-z]+)/))) | $.g"#),
        r#"%(w = "ab")"#
    );
    assert_eq!(
        answer(r#"= "ab12" | %(g = captures((/(?<w>[a-z]+)/)))"#),
        r#"%(g = %(w = "ab"))"#
    );
    assert_eq!(
        answer(r#"= @("ab12"; "c3") | map(captures((/(?<w>[a-z]+)/)))"#),
        r#"@%(@(w); %("ab"); %("c"))"#
    );
}

/// Refused where the query is read.
#[test]
fn a_literal_operand_is_the_regex_literal_with_a_named_group() {
    assert_eq!(
        refusal(r#"= "ab12" | captures((/[a-z]+/))"#),
        r#"error SYNTAX (query): parse error: 'captures((/[a-z]+/))' answers the pattern's named groups as a record, and this pattern names none: name a group, '(?<name>…)' (at character 21)"#
    );
    assert_eq!(
        refusal(r#"= "ab12" | captures("(?<w>[a-z]+)")"#),
        r#"error SYNTAX (query): parse error: 'captures("(?<w>[a-z]+)")': a literal is never read as a regular expression but the regex literal, written with its own parentheses, 'captures((/(?<name>…)/))'; a pattern read from the data is 'captures(::pattern)' (at character 35)"#
    );
    assert_eq!(
        refusal(r#"= "ab12" | captures((/(?<w>a/))"#),
        r#"error SYNTAX (query): parse error: bad regex '/(?<w>a/': unclosed group (at character 21)"#
    );
    assert_eq!(
        refusal(r#"= "ab12" | captures"#),
        r#"error REFUSED (query): refused: captures takes a pattern: the regex literal, captures((/(?<year>\d{4})/)), or one read from the data, captures(::pattern)"#
    );
}

/// One that names no group answers the empty record, one that is no regular expression null, each told once; a null pattern is null.
#[test]
fn a_pattern_read_from_the_data() {
    assert_eq!(
        answer(r#"= "ab12" | .p("(?<w>[a-z]+)") | captures($.p)"#),
        r#"%(w = "ab")"#
    );
    assert_eq!(
        answer(r#"= %(t = "ab12"; p = "(?<w>[a-z]+)") | %(g = :t | captures(:p))"#),
        r#"%(g = %(w = "ab"))"#
    );
    assert_eq!(
        answer(r#"= "ab12" | .p("[a-z]+") | captures($.p)"#),
        r#"%()
warning NO_NAMED_GROUP (captures): 1 pattern read from the data names no group (it: "[a-z]+"), and the command answered the empty record there; a group is named '(?<name>…)'. Spell it another way: qua man NO_NAMED_GROUP"#
    );
    assert_eq!(
        answer(r#"= @("ab12"; "cd") | .p("[a-z]+") | captures($.p)"#),
        r#"@(%(); %())
warning NO_NAMED_GROUP (captures): 2 patterns read from the data name no group (the first: "[a-z]+"), and the command answered the empty record there; a group is named '(?<name>…)'. Spell it another way: qua man NO_NAMED_GROUP"#
    );
    assert_eq!(
        answer(r#"= "ab12" | .p("(") | captures($.p)"#),
        r#"null
warning NOT_A_PATTERN (captures): 1 text read from the data as a pattern is no regular expression (it: "(": unclosed group), and the command answered null there. Spell it another way: qua man NOT_A_PATTERN"#
    );
    assert_eq!(answer(r#"= "ab12" | .p(null) | captures($.p)"#), r#"null"#);
    assert_eq!(
        answer(r#"= @("ab12"; "cd"; "e") | .p("(") | captures($.p)"#),
        r#"@(null; null; null)
warning NOT_A_PATTERN (captures): 3 texts read from the data as a pattern are no regular expression (the first: "(": unclosed group), and the command answered null there. Spell it another way: qua man NOT_A_PATTERN"#
    );
}

/// NOT_A_PATTERN in the comparison too: it is false there, as it was, and dropped the thread with no word.
#[test]
fn the_pattern_comparison_tells_a_text_that_is_no_pattern() {
    assert_eq!(
        answer(r#"= %(bad = "(") | ["ab12" == :bad]"#),
        r#"
warning NOT_A_PATTERN (==): 1 text read from the data as a pattern is no regular expression (it: "(": unclosed group), and the comparison was false there. Spell it another way: qua man NOT_A_PATTERN"#
    );
    assert_eq!(
        answer(r#"= @(%(bad = "("); %(bad = "a"); %(bad = "[")) | ... | ["ab12" == :bad] | :bad"#),
        r#"a
warning NOT_A_PATTERN (==): 2 texts read from the data as a pattern are no regular expression (the first: "(": unclosed group), and the comparison was false there. Spell it another way: qua man NOT_A_PATTERN"#
    );
    assert_eq!(
        answer(r#"= @(%(bad = "("); %(bad = "a")) | ... | ["ab12" !== :bad] | :bad"#),
        r#"
warning NOT_A_PATTERN (!==): 1 text read from the data as a pattern is no regular expression (it: "(": unclosed group), and the comparison was false there. Spell it another way: qua man NOT_A_PATTERN"#
    );
}

/// The canonical text is the call as it is written, and its own
/// canonical text.
#[test]
fn the_canonical_text_is_the_call_as_written() {
    assert_eq!(
        canonical(r#"= "ab12" | captures((/(?<w>[a-z]+)(?<n>\d+)/))"#),
        r#"= "ab12" | captures((/(?<w>[a-z]+)(?<n>\d+)/))"#
    );
    assert_eq!(
        canonical(r#"= "ab12" | captures((/(?<w>[a-z]+)(?<n>\d+)/))"#),
        r#"= "ab12" | captures((/(?<w>[a-z]+)(?<n>\d+)/))"#
    );
    assert_eq!(
        canonical(r#"= "a/b" | captures((/(?<l>[a-z])\/(?<r>[a-z])/))"#),
        r#"= "a/b" | captures((/(?<l>[a-z])\/(?<r>[a-z])/))"#
    );
    assert_eq!(
        canonical(r#"= "a/b" | captures((/(?<l>[a-z])\/(?<r>[a-z])/))"#),
        r#"= "a/b" | captures((/(?<l>[a-z])\/(?<r>[a-z])/))"#
    );
    assert_eq!(
        canonical(r#"= "AB12" | captures((/(?<w>[a-z]+)/i))"#),
        r#"= "AB12" | captures((/(?i)(?<w>[a-z]+)/))"#
    );
    assert_eq!(
        canonical(r#"= "AB12" | captures((/(?i)(?<w>[a-z]+)/))"#),
        r#"= "AB12" | captures((/(?i)(?<w>[a-z]+)/))"#
    );
    assert_eq!(
        canonical(r#"= "ab12" | .p("(?<w>[a-z]+)") | captures($.p)"#),
        r#"= "ab12" | .p("(?<w>[a-z]+)") | captures($.p)"#
    );
    assert_eq!(
        canonical(r#"= "ab12" | .p("(?<w>[a-z]+)") | captures($.p)"#),
        r#"= "ab12" | .p("(?<w>[a-z]+)") | captures($.p)"#
    );
}
