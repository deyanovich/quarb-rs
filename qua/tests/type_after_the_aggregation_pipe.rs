//! "`@| f` is `f(@_)`", and after the aggregation pipe "the topic is
//! the list of the peers' topics" (spec): `@| type` is `list`, for one
//! thread as for several, alone and as a field of a structured
//! command. `| type` names the one value in front of it. Until 0.80
//! the lone `@| type` answered one thread's own type, so the count of
//! threads decided the answer (the review of 2026-12-17,
//! commands-stdlib W4, read by lang on 2026-12-18).
//!
//! Every value held here is what the tool printed when the work was
//! built.

/// Standard output folded to one line; after it, behind ` !! `, what
/// standard error says.
fn qua(query: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .arg(query)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let fold = |b: &[u8]| {
        String::from_utf8_lossy(b)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let (o, e) = (fold(&out.stdout), fold(&out.stderr));
    if e.is_empty() {
        o
    } else {
        format!("{o} !! {e}")
    }
}

#[test]
fn the_type_after_the_aggregation_pipe_is_the_lists() {
    let mut wrong = Vec::new();
    for (query, want) in [
        ("= @(5) | ... @| type", "list"),
        ("= @(5; 6) | ... @| type", "list"),
        ("= @(5) | ... @| %(t = type)", "%(t = \"list\")"),
        ("= @(5; 6) | ... @| %(t = type)", "%(t = \"list\")"),
        ("= #(@(a; b); %(1; 2)) @| type", "list"),
        (
            "= #(@(a; b); %(1; 2)) @| @(header; dim; type)",
            "@(@(:a<*; int>; :b<*; int>); @(1; 2); \"list\")",
        ),
        ("= %(a = 1) @| type", "list"),
        // the plain pipe names the one value, as before
        ("= 5 | type", "int"),
        ("= @(5; 6) | type", "list"),
        ("= #(@(a; b); %(1; 2)) | type", "@(\"int\"; \"int\")"),
        (
            "= #(@(a; b); %(1; 2)) | @(header; dim; type)",
            "@(@(:a<*; int>; :b<*; int>); @(1; 2); @(\"int\"; \"int\"))",
        ),
        ("= @(5; 6) | ... | type", "int int"),
    ] {
        let got = qua(query);
        if got != want {
            wrong.push(format!("{query}\n    got:  {got}\n    want: {want}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// "After the aggregation pipe a field's command is the command that
/// pipe takes, and the field holds its answer" (spec: The Structured
/// Command): `jsonl` a line a thread, as one text; a command that
/// takes a size after that pipe refused for the size it leaves out,
/// in the words of the command there. After the plain pipe `ngrams`
/// keeps the text command's default of two, and a command the
/// aggregation pipe does not take reads the list of the topics.
#[test]
fn a_field_holds_what_its_command_answers_alone() {
    let mut wrong = Vec::new();
    for (query, want) in [
        ("= @(5; 6) | ... @| jsonl", "5 6"),
        ("= @(5; 6) | ... @| %(j = jsonl)", "%(j = \"5 6\")"),
        ("= @(5; 6) | ... @| %(j = jsonl | cc)", "%(j = 3)"),
        ("= @(5; 6) | ... @| @(jsonl; count)", "@(\"5 6\"; 2)"),
        ("= @(5; 6) | %(j = jsonl)", "%(j = \"[5, 6]\")"),
        (
            "= @(1; 2; 3) | ... @| ngrams",
            " !! error SYNTAX (query): parse error: ngrams takes the size of the window: ngrams(2) (at character 23)",
        ),
        (
            "= @(1; 2; 3) | ... @| %(g = ngrams)",
            " !! error REFUSED (query): refused: ngrams takes the size of the window: ngrams(2)",
        ),
        (
            "= @(1; 2; 3) | ... @| %(g = skipgrams)",
            " !! error REFUSED (query): refused: skipgrams takes the window size and the skips allowed: skipgrams(2; 1)",
        ),
        (
            "= @(1; 2; 3) | ... @| %(g = combinations)",
            " !! error REFUSED (query): refused: combinations takes the size of the subset: combinations(2)",
        ),
        (
            "= @(1; 2; 3) | ... @| %(g = ngrams(2); b = bigrams)",
            "%(g = @(@(1; 2); @(2; 3)); b = @(@(1; 2); @(2; 3)))",
        ),
        ("= @(1; 2; 3) | %(g = ngrams)", "%(g = @(@(1; 2); @(2; 3)))"),
        (
            "= \"to be or not\" | %(g = ngrams)",
            "%(g = @(\"to be\"; \"be or\"; \"or not\"))",
        ),
        // the aggregate push's body and a parenthesis are bodies of
        // the same kind
        ("= @(5; 6) | ... @| .j(jsonl) | $.j", "5 6"),
        (
            "= @(1; 2; 3) | ... @| .g(ngrams) | $.g",
            " !! error REFUSED (query): refused: ngrams takes the size of the window: ngrams(2)",
        ),
        ("= @(5; 6) | ... @| (jsonl)", "5 6"),
        // a value command of the plain pipe reads the list, as before
        (
            "= @(\"a\"; \"b\") | ... @| %(u = upper; n = count)",
            "%(u = @(\"A\"; \"B\"); n = 2)",
        ),
        ("= @(1; 2; 3) | ... @| %(s = shift)", "%(s = @(null; 1; 2))"),
        // a column whose command answers one value for the context
        (
            "= @(5; 6) | ... @| #(t = $_; j = jsonl)",
            "#(@(t; j); %(5; \"5 6\"); %(6; \"5 6\"))",
        ),
        (
            "= @(5; 6) | ... @| #(t = $_; n = count)",
            "#(@(t; n); %(5; 2); %(6; 2))",
        ),
    ] {
        let got = qua(query);
        if got != want {
            wrong.push(format!("{query}\n    got:  {got}\n    want: {want}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}
