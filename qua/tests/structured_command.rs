//! Head position: the structured command, the count rule, and a call
//! that an operator follows (0.79; the user's rulings of 2026-12-08
//! and 12-09: "head position (immediately following the pipe) is
//! stdin, otherwise it is op0 ... Structured commands fall under this
//! rule, with the interpretation that the entire structured command
//! is either in head position or not"; AS180, "yes, every value"; and
//! of `| round(1) + 1`, "its logic is simple - it's just | round(1) |
//! + 1").
//!
//! A record or a list that stands right after a pipe holds commands,
//! each at the head of its field or item, and each reads what the
//! pipe passes, its parentheses holding its operands: `| %(p90 =
//! percentile(90); r = round(1))`. A call written with exactly one
//! operand over the most its command takes is the nested form, its
//! first operand its input, after a pipe and in such a field alike:
//! `| upper(::name)`, `n = round(::lines; -2)`.
//!
//! Until 0.79 a call in a field took its first item for its input
//! whatever their number: `r = round(1)` answered 1 in silence and
//! `p90 = percentile(90)` was refused, and after a pipe the call one
//! over was refused with the nested spelling for its remedy.
//!
//! Every value held here is what the tool printed when the work was
//! built, read against the rulings before it was kept.

use std::path::{Path, PathBuf};

const DOC_JSON: &str = r#"{"title": "Odyssey", "books": [{"title": "Telemachus", "lines": 444}, {"title": "Pylos", "lines": 434}, {"title": "Sparta", "lines": 497}]}
"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-structcmd-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("doc.json"), DOC_JSON).unwrap();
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

/// Standard output without its last line end, standard error
/// trimmed, and whether the run succeeded.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .env_remove("QUARB_TRACK")
        .current_dir(dir)
        .args(command_line(args))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

/// One run held to what it printed, what it said and how it ended.
fn held(dir: &Path, args: &[&str], out: &str, err: &str, good: bool) {
    assert_eq!(
        qua(dir, args),
        (out.to_string(), err.to_string(), good),
        "{args:?}"
    );
}

/// His examples of the structured command, and commands with operands
/// beside bare ones: a list of commands, a record of commands, a list
/// nested in a record and a record in a record. A bracket after the
/// call reads inside its answer, as after a pipe. A projector in a
/// field reads the node beside a command that reads the topic. A
/// program of an environment at the head of a field reads the pipe's
/// value too, each written operand a word (IM23).
#[test]
fn a_command_with_operands_in_a_field_reads_the_pipes_value() {
    let d = fixture("a-command-with-operands-in-a-field-reads-the-pipes-value");
    held(
        &d,
        &["= @(1; 2; 3) | @(sum; min; max; mean)", "doc.json"],
        "@(6; 1; 3; 2.0)",
        "",
        true,
    );
    held(
        &d,
        &[
            "= @(1; 2; 3) | %(total = sum; range = @(min; max); avg = mean)",
            "doc.json",
        ],
        "%(total = 6; range = @(1; 3); avg = 2.0)",
        "",
        true,
    );
    held(
        &d,
        &["= @(3; 1; 2) | %(p = percentile(50); m = max)", "doc.json"],
        "%(p = 2; m = 3)",
        "",
        true,
    );
    held(
        &d,
        &[
            "= 3.14159 | %(r = round(1); s = round; t = round($_; 2); u = @(round(1); round(2)))",
            "doc.json",
        ],
        "%(r = 3.1; s = 3; t = 3.14; u = @(3.1; 3.14))",
        "",
        true,
    );
    held(
        &d,
        &["= 3.14159 | %(n = %(deep = round(2)))", "doc.json"],
        "%(n = %(deep = 3.14))",
        "",
        true,
    );
    held(
        &d,
        &[r#"= "a,b,c" | %(x = split(",")[1])"#, "doc.json"],
        r#"%(x = "a")"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/*::title | %(n = cc; s = substr(1..3))", "doc.json"],
        r#"%(n = 10; s = "Tel")
%(n = 5; s = "Pyl")
%(n = 6; s = "Spa")"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/*::title | %(::lines; n = cc)", "doc.json"],
        r#"%(lines = 444; n = 10)
%(lines = 434; n = 5)
%(lines = 497; n = 6)"#,
        "",
        true,
    );
    held(
        &d,
        &[
            r#"= "abc" | %(up = sh:tr(a-z; A-Z); back = sh:rev; n = cc)"#,
            "sh=shell:",
        ],
        r#"%(up = "ABC"; back = "cba"; n = 3)"#,
        "",
        true,
    );
    held(
        &d,
        &[
            r#"= "abc" | %(both = @(sh:tr(a-z; A-Z); sh:rev); bang = sh:tr(a-z; A-Z) ++ "!")"#,
            "sh=shell:",
        ],
        r#"%(both = @("ABC"; "cba"); bang = "ABC!")"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The count rule after a pipe and in a field: the first operand is the
/// input, a projector, a literal, the topic written out. `$_` among the
/// operands that are left reads the pipe's topic. Two operands over are
/// refused with the signature. A reducer has the count as well (AS201):
/// after the plain pipe `| sum(:x)` is `| :x | sum`, and in a field it is
/// the nested form as before.
#[test]
fn one_operand_over_is_the_nested_form() {
    let d = fixture("one-operand-over-is-the-nested-form");
    held(
        &d,
        &["/books/* | upper(::title)", "doc.json"],
        r#"TELEMACHUS
PYLOS
SPARTA"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/* | round(::lines; -2)", "doc.json"],
        r#"400.0
400.0
500.0"#,
        "",
        true,
    );
    held(&d, &[r#"= "ab" | upper("x")"#, "doc.json"], "X", "", true);
    held(
        &d,
        &["= 3.14159 | round($_; 1)", "doc.json"],
        "3.1",
        "",
        true,
    );
    held(
        &d,
        &["= 2 | round(3.14159; $_)", "doc.json"],
        "3.14",
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/* | %(t = upper(::title); n = round(::lines; -2))",
            "doc.json",
        ],
        r#"%(t = "TELEMACHUS"; n = 400.0)
%(t = "PYLOS"; n = 400.0)
%(t = "SPARTA"; n = 500.0)"#,
        "",
        true,
    );
    held(
        &d,
        &["= 3.14159 | round(1; 2; 3)", "doc.json"],
        "",
        "error SYNTAX (query): parse error: 'round' takes 1 operand at most, 3 given; the signature: round{number}(places?) (at character 26)",
        false,
    );
    held(
        &d,
        &["= 3.14159 | %(r = round(1; 2; 3))", "doc.json"],
        "",
        "error SYNTAX (query): parse error: 'round' takes 1 operand at most, 3 given; the signature: round{number}(places?) (at character 33)",
        false,
    );
    held(
        &d,
        &["/books/* | sum(::lines)", "doc.json"],
        r#"444
434
497"#,
        "warning NOT_A_LIST (pipeline): 'sum' takes a list: after the plain pipe it was handed a lone value 3 times (the first: 444) and read each as a list of one; the threads together are read after the aggregation pipe, '@| sum', and a list is handed to it as the topic, '::tags | sum'. Spell it another way: qua man NOT_A_LIST",
        true,
    );
    held(&d, &["= @(3; 1; 2) | sum($_)", "doc.json"], "6", "", true);
    held(
        &d,
        &["= @(%(x = 1); %(x = 2)) | sum(:x)", "doc.json"],
        "3",
        "",
        true,
    );
    held(
        &d,
        &["= %(x = @(1; 2)) | sum(:x)", "doc.json"],
        "3",
        "",
        true,
    );
    held(
        &d,
        &["= @(3; 1; 2) | sum($_; 1)", "doc.json"],
        "",
        "error SYNTAX (query): parse error: 'sum' takes no operand, 2 given; the signature: sum{stream}(-o|--of=expr? -b|--by=col…) (at character 25)",
        false,
    );
    held(
        &d,
        &["/books/* @| %(s = sum(::lines))", "doc.json"],
        "%(s = 1375)",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// After the aggregation pipe a reducer written with one operand over
/// the most it takes reads that operand on each member, as its `--of`
/// reads its key (AS201): `@| sum(::lines)` is `@| sum(--of=::lines)`,
/// which is also its canonical text. A reducer with an operand of its
/// own counts from there: `@| first(::title; 1)` is the first title,
/// where `@| first(::title)` writes the title for the number and keeps
/// its refusal. Two operands over, and the operand beside a written
/// `--of`, are refused with the signature. So is a literal written as
/// the one operand more (AS205): a constant read on each member is never
/// meant. The word that became a switch keeps its pointer.
#[test]
fn a_reducer_after_the_aggregation_pipe_reads_the_operand_on_each_member() {
    let d = fixture("a-reducer-after-the-aggregation-pipe-reads-the-operand-on-each-member");
    held(
        &d,
        &["/books/* @| sum(::lines)", "doc.json"],
        "1375",
        "",
        true,
    );
    held(
        &d,
        &["/books/* @| sum(--of=::lines)", "doc.json"],
        "1375",
        "",
        true,
    );
    held(
        &d,
        &["/books/* @| count(::lines)", "doc.json"],
        "3",
        "",
        true,
    );
    held(
        &d,
        &["/books/* @| mean(::lines) | round(1)", "doc.json"],
        "458.3",
        "",
        true,
    );
    held(
        &d,
        &["/books/* @| first(::title; 1)", "doc.json"],
        "Telemachus",
        "",
        true,
    );
    held(
        &d,
        &["/books/* @| first(::title)", "doc.json"],
        "",
        "error REFUSED (query): refused: first: '::title' is read on each thread, and the threads disagree: Telemachus on the first, Pylos on thread 2. One value for the context is pushed before the pipe, or reduced inside the operand",
        false,
    );
    held(
        &d,
        &["/books/* @| percentile(::lines; 50)", "doc.json"],
        "444",
        "",
        true,
    );
    held(
        &d,
        &[r#"/books/* @| join(::title; ", ")"#, "doc.json"],
        "Telemachus, Pylos, Sparta",
        "",
        true,
    );
    held(
        &d,
        &["/books/* @| unique(::title)", "doc.json"],
        r#"Telemachus
Pylos
Sparta"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/*::lines @| sum($_)", "doc.json"],
        "1375",
        "",
        true,
    );
    held(
        &d,
        &["/books/* @| sum(::lines; ::title)", "doc.json"],
        "",
        "error SYNTAX (query): parse error: 'sum' takes no operand, 2 given; the signature: sum{stream}(-o|--of=expr? -b|--by=col…) (at character 33)",
        false,
    );
    held(
        &d,
        &["/books/* @| sum(::lines; --of=::lines)", "doc.json"],
        "",
        "error SYNTAX (query): parse error: 'sum' takes no operand, 1 given; the signature: sum{stream}(-o|--of=expr? -b|--by=col…) (at character 38)",
        false,
    );
    held(
        &d,
        &["/books/*::lines @| std(sample)", "doc.json"],
        "",
        "error SYNTAX (query): parse error: 'sample' is an option: write std(--sample) (at character 30)",
        false,
    );
    held(
        &d,
        &["/books/*::title @| sort(ru-RU; sv-SE)", "doc.json"],
        "",
        "error SYNTAX (query): parse error: 'sort' takes 1 operand at most, 2 given; the signature: sort{stream}(LOCALE?; -a|--atergo -d|--desc -i|--ignore-case -l|--lower-first -u|--upper-first --as=kind? -o|--of=expr?) / sort{record}(LOCALE?; -a|--atergo -d|--desc -i|--ignore-case -l|--lower-first -u|--upper-first -v|--value) (at character 37)",
        false,
    );
    held(
        &d,
        &["/books/* @| sort(::title; sv-SE)", "doc.json"],
        r#"Pylos
Sparta
Telemachus"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/* @| sum(5)", "doc.json"],
        "",
        "error SYNTAX (query): parse error: 'sum' takes no operand, 1 given; the signature: sum{stream}(-o|--of=expr? -b|--by=col…) (at character 18)",
        false,
    );
    held(
        &d,
        &[r#"/books/* @| join("x"; ", ")"#, "doc.json"],
        "",
        "error SYNTAX (query): parse error: 'join' takes 1 operand at most, 2 given; the signature: join{stream}(sep?; -o|--of=expr?) (at character 27)",
        false,
    );
    held(
        &d,
        &["--expand", "/books/* @| sum(::lines)"],
        "/books/* @| sum(--of=::lines)",
        "",
        true,
    );
    held(
        &d,
        &["--expand", "/books/* @| first(::title; 1)"],
        "/books/* @| first(1; --of=::title)",
        "",
        true,
    );
    held(
        &d,
        &["--expand", "/books/* | sum(::lines)"],
        "/books/* | (sum(::lines))",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A refusal that says what the written word was meant for stays after
/// a pipe, where the count would read the word as an input and answer
/// null in silence: a text handed to `datetime` names `strptime` (the
/// ruling of 2026-11-10), and a word that became a flag names the flag.
/// A value that is no text is the input by the count. Two operands over
/// are refused with the signature alone, a read among them or not.
#[test]
fn a_refusal_that_points_stays() {
    let d = fixture("a-refusal-that-points-stays");
    held(
        &d,
        &[r#"= "2024-01-01" | datetime(ru)"#, "doc.json"],
        "",
        "error SYNTAX (query): parse error: 'datetime' takes no operand: it reads ISO 8601 text; a locale's words are read by strptime(fmt; LOCALE) (at character 29)",
        false,
    );
    held(
        &d,
        &[r#"= 1 | datetime("2024-01-01")"#, "doc.json"],
        "",
        "error SYNTAX (query): parse error: 'datetime' takes no operand: it reads ISO 8601 text; a locale's words are read by strptime(fmt; LOCALE) (at character 28)",
        false,
    );
    held(
        &d,
        &["= 1 | datetime(2024-01-01)", "doc.json"],
        "2024-01-01",
        "",
        true,
    );
    held(
        &d,
        &["= 2048_B | scale(binary)", "doc.json"],
        "",
        "error SYNTAX (query): parse error: 'binary' is a flag: write scale(--binary) (at character 24)",
        false,
    );
    held(
        &d,
        &["= 2048_B | scale(--binary)", "doc.json"],
        "2_KiB",
        "",
        true,
    );
    held(
        &d,
        &["/books/* | substr(::title; 1..3)", "doc.json"],
        r#"Tel
Pyl
Spa"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/* | substr(::title; 1..3; 5)", "doc.json"],
        "",
        "error SYNTAX (query): parse error: 'substr' takes 1 operand at most, 3 given; the signature: substr{text}(range) (at character 35)",
        false,
    );
    held(
        &d,
        &["= 1 | abs(3 - 5; 2)", "doc.json"],
        "",
        "error SYNTAX (query): parse error: 'abs' takes no operand, 2 given; the signature: abs{number}() (at character 19)",
        false,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// After a pipe a call with operands heads an expression as a bare
/// command does: the call reads the pipe's value and the operator works
/// on its result. The rest keeps its precedence. The call is read as it
/// is alone: one operand over it is the nested form, a reducer too. In
/// a field the same, and a call further on in the field is the nested
/// form.
#[test]
fn an_operator_after_a_call_takes_its_result() {
    let d = fixture("an-operator-after-a-call-takes-its-result");
    held(
        &d,
        &["= 3.14159 | round(1) + 1", "doc.json"],
        "4.1",
        "",
        true,
    );
    held(
        &d,
        &["= 3.14159 | round(1) | + 1", "doc.json"],
        "4.1",
        "",
        true,
    );
    held(&d, &["= 3.7 | round + 1 * 2", "doc.json"], "6", "", true);
    held(
        &d,
        &["= 3.14159 | round($_; 1) + 1", "doc.json"],
        "4.1",
        "",
        true,
    );
    held(
        &d,
        &[r#"/books/* | upper(::title) ++ "!""#, "doc.json"],
        r#"TELEMACHUS!
PYLOS!
SPARTA!"#,
        "",
        true,
    );
    held(&d, &["= @(1; 2) | sum($_) + 1", "doc.json"], "4", "", true);
    held(
        &d,
        &[r#"= "2024-01-01" | datetime(ru) ++ "x""#, "doc.json"],
        "",
        "error SYNTAX (query): parse error: 'datetime' takes no operand: it reads ISO 8601 text; a locale's words are read by strptime(fmt; LOCALE) (at character 31)",
        false,
    );
    held(
        &d,
        &[r#"/books/*[1]::title | substr(1..3) ++ "!""#, "doc.json"],
        "Tel!",
        "",
        true,
    );
    held(
        &d,
        &[
            "= 3.14159 | %(g = round(1) + 1; h = 1 + round(1); i = (round(1)) + 1)",
            "doc.json",
        ],
        "%(g = 4.1; h = 2; i = 2)",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A value command refuses a quarq that was not dereferenced when it
/// runs, whichever way it arrived: the pipe, the count, a field, an item
/// of a list (AS202). The refusal names the dereferenced spelling, which
/// runs the quarq. `type` reads its kind, `default` hands it on, a
/// serialization prints it, a command over a list counts it as an item,
/// and `map` takes it for its operand. Until 0.79 the command read the
/// quarq's text, or answered null.
#[test]
fn a_quarq_that_was_not_dereferenced_is_no_input() {
    let d = fixture("a-quarq-that-was-not-dereferenced-is-no-input");
    held(
        &d,
        &["= q(upper) | .f | $.f | upper", "doc.json"],
        "",
        "error REFUSED (query): refused: 'upper' takes a value, and its input is a quarq that was not dereferenced: what a quarq held in '.f' answers is written '&$.f'",
        false,
    );
    held(
        &d,
        &[r#"= q(upper) | .f | "abc" | upper($.f)"#, "doc.json"],
        "",
        "error REFUSED (query): refused: 'upper' takes a value, and its input is a quarq that was not dereferenced: what a quarq held in '.f' answers is written '&$.f'",
        false,
    );
    held(
        &d,
        &["= q(= 3.14159) | .f | %(r = round($.f; 1))", "doc.json"],
        "",
        "error REFUSED (query): refused: 'round' takes a value, and its input is a quarq that was not dereferenced: what a quarq held in '.f' answers is written '&$.f'",
        false,
    );
    held(
        &d,
        &[r#"= q(upper) | .f | @($.f; "a") | upper"#, "doc.json"],
        "",
        "error REFUSED (query): refused: 'upper' takes a value, and its input is a quarq that was not dereferenced: what a quarq held in '.f' answers is written '&$.f'",
        false,
    );
    held(
        &d,
        &["= q(upper) | .f | $.f | year", "doc.json"],
        "",
        "error REFUSED (query): refused: 'year' takes a value, and its input is a quarq that was not dereferenced: what a quarq held in '.f' answers is written '&$.f'",
        false,
    );
    held(
        &d,
        &[r#"= q(upper) | .f | "abc" | &$.f"#, "doc.json"],
        "ABC",
        "",
        true,
    );
    held(
        &d,
        &[
            r#"= q(upper) | .f | "abc" | %(u = &$.f; n = cc)"#,
            "doc.json",
        ],
        r#"%(u = "ABC"; n = 3)"#,
        "",
        true,
    );
    held(
        &d,
        &["= q(round(1)) | .q | 3.14159 | &$.q", "doc.json"],
        "3.1",
        "",
        true,
    );
    held(
        &d,
        &["= q(upper) | .f | $.f | type", "doc.json"],
        "quarq",
        "",
        true,
    );
    held(
        &d,
        &[r#"= q(upper) | .f | $.f | default("x")"#, "doc.json"],
        "q(upper)",
        "",
        true,
    );
    held(
        &d,
        &["= q(upper) | .f | $.f | json", "doc.json"],
        r#""q(upper)""#,
        "",
        true,
    );
    held(
        &d,
        &["= q(upper) | .f | @($.f; $.f) | count", "doc.json"],
        "2",
        "",
        true,
    );
    held(
        &d,
        &[r#"= "abc" | map(q(upper))"#, "doc.json"],
        "ABC",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A comparison, the null default, a logical operator, the conditional
/// and the switch follow a command at the head of a stage as they follow
/// it in a field (AS200: "make it consistent, stage and fields alike"):
/// `| round > 3` is `| round | > 3`. Each was refused after a pipe as
/// trailing input. After the aggregation pipe the same, the command over
/// the context. An operator follows the command's brackets too. A
/// comparison glued to its right side is no comparison, as before.
#[test]
fn any_operator_follows_a_command_at_the_head_of_a_stage() {
    let d = fixture("any-operator-follows-a-command-at-the-head-of-a-stage");
    held(&d, &["= 3.7 | round > 3", "doc.json"], "true", "", true);
    held(
        &d,
        &[r#"= "abc" | upper ?? "none""#, "doc.json"],
        "ABC",
        "",
        true,
    );
    held(
        &d,
        &[r#"= null | upper ?? "none""#, "doc.json"],
        "none",
        "",
        true,
    );
    held(
        &d,
        &[r#"= "abc" | cc > 2 ? "long" : "short""#, "doc.json"],
        "long",
        "",
        true,
    );
    held(&d, &["= 3.7 | round = 4", "doc.json"], "true", "", true);
    held(&d, &["= 3.7 | round && true", "doc.json"], "true", "", true);
    held(
        &d,
        &[r#"= "abc" | upper || "x""#, "doc.json"],
        "true",
        "",
        true,
    );
    held(
        &d,
        &[r#"= 3.7 | round ?= 4 ? "four" : "other""#, "doc.json"],
        "four",
        "",
        true,
    );
    held(
        &d,
        &["= 3.14159 | round(1) > 3", "doc.json"],
        "true",
        "",
        true,
    );
    held(
        &d,
        &[
            r#"= 3.14159 | round(1) + 1 > 4 ? "big" : "small""#,
            "doc.json",
        ],
        "big",
        "",
        true,
    );
    held(
        &d,
        &["= 3.14159 | round(1) ?? 0", "doc.json"],
        "3.1",
        "",
        true,
    );
    held(
        &d,
        &[r#"= "a,b,c" | split(",")[1] ++ "!""#, "doc.json"],
        "a!",
        "",
        true,
    );
    held(
        &d,
        &[
            r#"= 3.14159 | %(big = round(1) > 3; s = round(1) > 3 ? "big" : "small"; d = round(1) ?? 0)"#,
            "doc.json",
        ],
        r#"%(big = true; s = "big"; d = 3.1)"#,
        "",
        true,
    );
    held(
        &d,
        &[
            r#"= "abc" | %(long = cc >= 2; ok = cc > 2 && cc < 9)"#,
            "doc.json",
        ],
        "%(long = true; ok = true)",
        "",
        true,
    );
    held(&d, &["/books/* @| count > 2", "doc.json"], "true", "", true);
    held(
        &d,
        &[r#"/books/* @| count > 2 ? "many" : "few""#, "doc.json"],
        "many",
        "",
        true,
    );
    held(
        &d,
        &["/books/*::lines @| sum ?? 0", "doc.json"],
        "1375",
        "",
        true,
    );
    held(
        &d,
        &["/books/*::lines @| percentile(50) + 1", "doc.json"],
        "445",
        "",
        true,
    );
    held(
        &d,
        &["/books/* @| sum(::lines) + 1", "doc.json"],
        "1376",
        "",
        true,
    );
    held(
        &d,
        &[r#"/books/* @| upper > "a""#, "doc.json"],
        "",
        "error SYNTAX (query): parse error: 'upper' takes one value at a time: write '| upper' (at character 19)",
        false,
    );
    held(
        &d,
        &["= 3.7 | round >3", "doc.json"],
        "",
        "error SYNTAX (query): parse error: unexpected trailing input at '>' (at character 15)",
        false,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// After the aggregation pipe the commands read the context, after the
/// map pipe each item. A record glued to a path is the record after the
/// pipe, and so is a record glued to a value by the colon (AS204):
/// `$.r:%(g = round(1))` is `$.r | %(g = round(1))`, where until 0.79
/// it rounded 1. As after the pipe, a record with a projection among its
/// items is the projector applied, on a list of records each item, and
/// any other is the constructor on the value as a whole.
#[test]
fn after_each_pipe_and_glued_to_a_path() {
    let d = fixture("after-each-pipe-and-glued-to-a-path");
    held(
        &d,
        &[
            "/books/*::lines @| %(n = count; p = percentile(50))",
            "doc.json",
        ],
        "%(n = 3; p = 444)",
        "",
        true,
    );
    held(
        &d,
        &["/books/*::lines @| @(sum; percentile(50))", "doc.json"],
        "@(1375; 444)",
        "",
        true,
    );
    held(
        &d,
        &["= @(1.26; 2.71) $| %(r = round(1); u = round)", "doc.json"],
        "@%(@(r; u); %(1.3; 1); %(2.7; 3))",
        "",
        true,
    );
    held(
        &d,
        &["= @(1.26; 2.71) $| round(1) + 1", "doc.json"],
        "@(2.3; 3.7)",
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/*::lines:%(r = round(-1); q = round(-2))",
            "doc.json",
        ],
        r#"%(r = 440.0; q = 400.0)
%(r = 430.0; q = 400.0)
%(r = 500.0; q = 500.0)"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/*:%(t = upper(::title); l = ::lines | round(-1))",
            "doc.json",
        ],
        r#"%(t = "TELEMACHUS"; l = 440.0)
%(t = "PYLOS"; l = 430.0)
%(t = "SPARTA"; l = 500.0)"#,
        "",
        true,
    );
    held(
        &d,
        &["= 3.14159 | .r | $.r:%(g = round(1))", "doc.json"],
        "%(g = 3.1)",
        "",
        true,
    );
    held(
        &d,
        &["= 3.14159 | .r | $.r | %(g = round(1))", "doc.json"],
        "%(g = 3.1)",
        "",
        true,
    );
    held(
        &d,
        &["= 3.14159 | $_:%(g = round(1); n = cc)", "doc.json"],
        "%(g = 3.1; n = 7)",
        "",
        true,
    );
    held(
        &d,
        &["= @(%(a = 1); %(a = 2)) | $_:%(n = count)", "doc.json"],
        "%(n = 2)",
        "",
        true,
    );
    held(
        &d,
        &["= @(%(a = 1); %(a = 2)) | %(n = count)", "doc.json"],
        "%(n = 2)",
        "",
        true,
    );
    held(
        &d,
        &["= @(%(a = 1); %(a = 2)) | $_:%(:a; n = 5)", "doc.json"],
        "@%(@(a; n); %(1; 5); %(2; 5))",
        "",
        true,
    );
    held(
        &d,
        &[
            "= %(a = 2.718; b = 1) | .r | $.r:%(:a; g = :a | round(1); h = round(:a; 1))",
            "doc.json",
        ],
        "%(a = 2.718; g = 2.7; h = 2.7)",
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/*[1] | $_:%(t = upper(::title); l = ::lines<float>)",
            "doc.json",
        ],
        r#"%(t = "TELEMACHUS"; l = 444.0)"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A push's body, a bracket's condition and a parenthesis are value
/// positions: a call there takes its first item for its input, as
/// before. So do the items of a list and of a table shape applied by the
/// glued colon, to a path or to a value, and a call that does not begin
/// its field. A program's call there takes its first operand for its
/// input, the reading every field had until 0.79: in a parenthesis and
/// in a push's body. `echo` prints its words and reads no input, so the
/// topic written first is printed at the field's head and lost in the
/// parenthesis.
#[test]
fn what_is_not_head_position() {
    let d = fixture("what-is-not-head-position");
    held(
        &d,
        &["= 3.14159 | .r(round(1)) | $.r", "doc.json"],
        "1",
        "",
        true,
    );
    held(
        &d,
        &["= 3.14159 | [round($_; 1) > 3]", "doc.json"],
        "3.14159",
        "",
        true,
    );
    held(&d, &["= 3.14159 | (round(1))", "doc.json"], "1", "", true);
    held(
        &d,
        &["/books/*:@(upper(::title); round(::lines; -2))", "doc.json"],
        r#"@("TELEMACHUS"; 400.0)
@("PYLOS"; 400.0)
@("SPARTA"; 500.0)"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/* | #(::title; n = upper(::title))", "doc.json"],
        r#"#(@(title; n);
  %("Telemachus"; "TELEMACHUS"))
#(@(title; n);
  %("Pylos"; "PYLOS"))
#(@(title; n);
  %("Sparta"; "SPARTA"))"#,
        "",
        true,
    );
    held(
        &d,
        &[
            r#"/books/*[1]::title | "Read: " ++ substr(1..3)"#,
            "doc.json",
        ],
        "",
        "error SYNTAX (query): parse error: 'substr(...)' as an operand cannot take a range or a key as its topic (at character 45)",
        false,
    );
    held(
        &d,
        &[
            r#"= "abc" | %(a = (sh:tr($_; a-z; A-Z)); b = $_ | sh:tr(a-z; A-Z))"#,
            "sh=shell:",
        ],
        r#"%(a = "ABC"; b = "ABC")"#,
        "",
        true,
    );
    held(
        &d,
        &[r#"= "abc" | .u(sh:tr($_; a-z; A-Z)) | $.u"#, "sh=shell:"],
        "ABC",
        "",
        true,
    );
    held(
        &d,
        &[
            r#"= "abc" | %(word = sh:echo($_); input = (sh:echo($_)))"#,
            "sh=shell:",
        ],
        r#"%(word = "abc"; input = "")"#,
        "",
        true,
    );
    held(
        &d,
        &["= 3.14159 | (%(g = round(1)))", "doc.json"],
        "%(g = 1)",
        "",
        true,
    );
    held(
        &d,
        &["= 3.14159 | .r | $.r:(%(g = round(1)))", "doc.json"],
        "%(g = 1)",
        "",
        true,
    );
    held(
        &d,
        &[
            "= @(%(a = 1); %(a = 2)) | .r | $.r:(%(n = count))",
            "doc.json",
        ],
        "@%(@(n); %(1); %(1))",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The ampersand marks a value among a call's operands. Where the item
/// it marks is the call's input, by the count after a pipe or in a value
/// position, the call is refused and the refusal names the read written
/// bare and the read before a pipe. A trait after the dereferenced read
/// is refused with the typed read's own spellings.
#[test]
fn the_ampersand_is_no_input() {
    let d = fixture("the-ampersand-is-no-input");
    held(
        &d,
        &[r#"= "ab" | upper(&::name)"#, "doc.json"],
        "",
        "error SYNTAX (query): parse error: 'upper(&::name)': the ampersand marks a value among a call's operands, and the first item of this call is its input, which is written bare: 'upper(::name)', or before a pipe, '::name | upper' (at character 23)",
        false,
    );
    held(
        &d,
        &["/books/*[1] | %(u = upper(&::title); k = 1)", "doc.json"],
        "",
        "error SYNTAX (query): parse error: 'upper(&::title)': the ampersand marks a value among a call's operands, and the first item of this call is its input, which is written bare: 'upper(::title)', or before a pipe, '::title | upper' (at character 36)",
        false,
    );
    held(
        &d,
        &[r#"/books/*[1] | (levenshtein(&::title; "x"))"#, "doc.json"],
        "",
        r#"error SYNTAX (query): parse error: 'levenshtein(&::title; "x")': the ampersand marks a value among a call's operands, and the first item of this call is its input, which is written bare: 'levenshtein(::title; "x")', or before a pipe, '::title | levenshtein("x")' (at character 42)"#,
        false,
    );
    held(
        &d,
        &["/books/*[1]::lines | round(&::lines<int>)", "doc.json"],
        "",
        "error SYNTAX (query): parse error: '&::lines<…>': the ampersand dereferences a projection written with no trait. A typed read stands bare among a call's operands, 'round(::lines<int>)', or is pushed before the call, '| .n(::lines<int>)', and read as '$.n' (at character 28)",
        false,
    );
    held(
        &d,
        &["/books/*[1] | %(u = default(&::title))", "doc.json"],
        r#"%(u = "Telemachus")"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A head call that is a whole field prints as written. Inside an
/// expression it prints with its input, since its parentheses alone
/// would read back as the nested form, and the nested form prints its
/// pipe. Each is a fixed point. A program's call in head position
/// prints as written where it is a whole field, and with its input
/// inside an expression. One read in an operand position keeps its
/// parenthesis as a field's value, a field of a structure applied to the
/// topic among them, which prints as the structure after the pipe: bare,
/// the call would read back in head position. An expression that a head
/// call opens prints the call with its input wherever the whole is put
/// in a parenthesis, and a record glued to a value prints as the pipe
/// form it is.
#[test]
fn the_canonical_text() {
    let d = fixture("the-canonical-text");
    held(
        &d,
        &[
            "--expand",
            "= 3.14159 | %(r = round(1); g = round(1) + 1; u = @(round(1); upper(::x)))",
        ],
        "= 3.14159 | %(r = round(1); g = ($_ | round(1)) + 1; u = @(round(1); (::x | upper)))",
        "",
        true,
    );
    held(
        &d,
        &[
            "--expand",
            "= 3.14159 | %(r = round(1); g = ($_ | round(1)) + 1; u = @(round(1); (::x | upper)))",
        ],
        "= 3.14159 | %(r = round(1); g = ($_ | round(1)) + 1; u = @(round(1); (::x | upper)))",
        "",
        true,
    );
    held(
        &d,
        &["--expand", "= 3.14159 | round(1) + 1"],
        "= 3.14159 | ($_ | round(1)) + 1",
        "",
        true,
    );
    held(
        &d,
        &["--expand", "= 3.14159 | ($_ | round(1)) + 1"],
        "= 3.14159 | ($_ | round(1)) + 1",
        "",
        true,
    );
    held(
        &d,
        &["--expand", "/books/* | upper(::title)"],
        "/books/* | (::title | upper)",
        "",
        true,
    );
    held(
        &d,
        &["--expand", "/books/*:%(r = round(1))"],
        "/books/* | %(r = round(1))",
        "",
        true,
    );
    held(
        &d,
        &["--expand", "/books/*::lines @| @(sum; percentile(50))"],
        "/books/*::lines @| @(sum; percentile(50))",
        "",
        true,
    );
    held(
        &d,
        &["--expand", r#"= "abc" | sh:tr(a-z; A-Z) ++ "!""#],
        r#"= "abc" | ($_ | sh:tr("a-z"; "A-Z")) ++ "!""#,
        "",
        true,
    );
    held(
        &d,
        &["--expand", r#"= "abc" | ($_ | sh:tr(a-z; A-Z)) ++ "!""#],
        r#"= "abc" | ($_ | sh:tr("a-z"; "A-Z")) ++ "!""#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--expand",
            r#"= "abc" | %(up = sh:tr(a-z; A-Z); v = sh:tr(a-z; A-Z) ++ "!")"#,
        ],
        r#"= "abc" | %(up = sh:tr("a-z"; "A-Z"); v = ($_ | sh:tr("a-z"; "A-Z")) ++ "!")"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--expand",
            r#"= "abc" | %(up = sh:tr("a-z"; "A-Z"); v = ($_ | sh:tr("a-z"; "A-Z")) ++ "!")"#,
        ],
        r#"= "abc" | %(up = sh:tr("a-z"; "A-Z"); v = ($_ | sh:tr("a-z"; "A-Z")) ++ "!")"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--expand",
            r#"= "abc" | %(up = (sh:tr($_; a-z; A-Z)); l = @((sh:tr($_; a-z; A-Z)); cc))"#,
        ],
        r#"= "abc" | %(up = (sh:tr($_; "a-z"; "A-Z")); l = @((sh:tr($_; "a-z"; "A-Z")); cc))"#,
        "",
        true,
    );
    held(
        &d,
        &["--expand", r#"= "abc" | $_:%(up = sh:tr($_; a-z; A-Z))"#],
        r#"= "abc" | %(up = sh:tr($_; "a-z"; "A-Z"))"#,
        "",
        true,
    );
    held(
        &d,
        &["--expand", r#"= "abc" | .u(sh:tr($_; a-z; A-Z)) | $.u"#],
        r#"= "abc" | .u(sh:tr($_; "a-z"; "A-Z")) | $.u"#,
        "",
        true,
    );
    held(
        &d,
        &["--expand", "= 3.7 | round > 3"],
        "= 3.7 | ((round) > 3)",
        "",
        true,
    );
    held(
        &d,
        &["--expand", "= 3.14159 | round(1) ?? 0"],
        "= 3.14159 | ($_ | round(1)) ?? 0",
        "",
        true,
    );
    held(
        &d,
        &["--expand", "= 3.14159 | (($_ | round(1)) ?? 0)"],
        "= 3.14159 | ($_ | round(1)) ?? 0",
        "",
        true,
    );
    held(
        &d,
        &[
            "--expand",
            r#"= 3.14159 | round(1) + 1 > 4 ? "big" : "small""#,
        ],
        r#"= 3.14159 | (($_ | round(1)) + 1 > 4 ? "big" : "small")"#,
        "",
        true,
    );
    held(
        &d,
        &["--expand", r#"= "a,b,c" | split(",")[1]"#],
        r#"= "a,b,c" | split(",")[1]"#,
        "",
        true,
    );
    held(
        &d,
        &["--expand", r#"= "a,b,c" | split(",")[1] ++ "!""#],
        r#"= "a,b,c" | ($_ | split(","))[1] ++ "!""#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--expand",
            r#"= "a,b,c" | %(x = split(",")[1]; y = split(",")[1] ++ "!")"#,
        ],
        r#"= "a,b,c" | %(x = split(",")[1]; y = ($_ | split(","))[1] ++ "!")"#,
        "",
        true,
    );
    held(
        &d,
        &["--expand", "/books/* @| count > 2"],
        "/books/* @| ((count) > 2)",
        "",
        true,
    );
    held(
        &d,
        &["--expand", "= 3.14159 | .r | $.r:%(g = round(1))"],
        "= 3.14159 | .r | ($.r | %(g = round(1)))",
        "",
        true,
    );
    held(
        &d,
        &["--expand", "= 3.14159 | $_:%(g = round(1); n = cc)"],
        "= 3.14159 | %(g = round(1); n = cc)",
        "",
        true,
    );
    held(
        &d,
        &["--expand", "= 3.14159 | .r | $.r:(%(g = round(1)))"],
        "= 3.14159 | .r | $.r:(%(g = (1 | round)))",
        "",
        true,
    );
    held(
        &d,
        &["--expand", "= 3.14159 | .r | $.r:(%(g = (1 | round)))"],
        "= 3.14159 | .r | $.r:(%(g = (1 | round)))",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}
