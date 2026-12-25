//! The columns `csv` and `pretty` name are names (spec: named columns,
//! "a bare name being a string as in operand position"), after the
//! plain pipe as after `@|`. Until 0.80 an operand that is no name was
//! dropped in silence after the plain pipe and every column printed
//! (`| pretty(:b)` drew the whole table), where `@| pretty(:b)` is
//! refused when the query is read. The review of 2026-12-17,
//! commands-stdlib W5, lang's reading of 2026-12-18: the plain pipe
//! refuses what `@|` refuses. Whether a projector should name the
//! column there is a question of its own (lang's L11).
//!
//! Every value held here is what the tool printed when the work was
//! built.

/// Standard output folded to one line; after it, behind ` !! `, what
/// standard error says, folded the same.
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

/// Every query answers what is written beside it; the ones that do
/// not are printed together.
fn held(pairs: &[(&str, &str)]) {
    let mut wrong = Vec::new();
    for (query, want) in pairs {
        let got = qua(query);
        if got != *want {
            wrong.push(format!("{query}\n    got:  {got}\n    want: {want}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// The projector, an expression and a number, after `|` and `@|`.
#[test]
fn an_operand_that_is_no_name_is_refused_after_either_pipe() {
    held(&[
        (
            r#"= #(@(a; b); %(1; 2)) | pretty(:b)"#,
            " !! error SYNTAX (query): parse error: pretty takes column names: pretty, pretty(year; title) (at character 34)",
        ),
        (
            r#"= #(@(a; b); %(1; 2)) | csv(:b)"#,
            " !! error SYNTAX (query): parse error: csv takes column names: csv, csv(year; title) (at character 31)",
        ),
        (
            r#"= #(@(a; b); %(1; 2)) | csv(1 + 1)"#,
            " !! error SYNTAX (query): parse error: csv takes column names: csv, csv(year; title) (at character 34)",
        ),
        (
            r#"= #(@(a; b); %(1; 2)) | pretty(1)"#,
            " !! error SYNTAX (query): parse error: pretty takes column names: pretty, pretty(year; title) (at character 33)",
        ),
        (
            r#"= #(@(a; b); %(1; 2)) | :* @| pretty(:b)"#,
            " !! error SYNTAX (query): parse error: pretty takes column names: pretty, pretty(year; title) (at character 40)",
        ),
        (
            r#"= #(@(a; b); %(1; 2)) | :* @| csv(:b)"#,
            " !! error SYNTAX (query): parse error: csv takes column names: csv, csv(year; title) (at character 37)",
        ),
    ]);
}

/// The bare name, the quoted one, the options and the delimiter.
#[test]
fn a_name_an_option_and_the_delimiter_stand() {
    held(&[
        (r#"= #(@(a; b); %(1; 2)) | pretty(b)"#, "b - 2"),
        (r#"= #(@(a; b); %(1; 2)) | pretty("b")"#, "b - 2"),
        (r#"= #(@(a; b); %(1; 2)) | csv(b)"#, "b 2"),
        (r#"= #(@(a; b); %(1; 2)) | csv(b; a)"#, "b,a 2,1"),
        (r#"= #(@(a; b); %(1; 2)) | csv(";")"#, "a;b 1;2"),
        (r#"= #(@(a; b); %(1; 2)) | csv(";"; b)"#, "b 2"),
        (
            r#"= #(@(a; b); %(1.25; 2)) | pretty(--precision=1)"#,
            "a b --- - 1.2 2",
        ),
        (r#"= #(@(a; b); %(1; 2)) | csv"#, "a,b 1,2"),
        (r#"= #(@(a; b); %(1; 2)) | pretty"#, "a b - - 1 2"),
    ]);
}

/// The refusal names the projector, the spelling it shows.
#[test]
fn autocast_and_clean_say_how_a_column_is_named() {
    held(&[
        (
            r#"= #(@(a); %("1")) | autocast(1)"#,
            " !! error REFUSED (query): refused: autocast: autocast names its columns by projector: autocast(:a; :b), or alone for every undeclared column",
        ),
        (
            r#"= #(@(a); %(" x ")) | clean(1)"#,
            " !! error REFUSED (query): refused: clean: clean names its columns by projector: clean(:a; :b), or alone for every text column",
        ),
    ]);
}
