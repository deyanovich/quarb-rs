//! Translate a Quarb query (argv or stdin) to a SQL SELECT statement. Notes and
//! warnings go to stderr, the statement to stdout.
//!
//! A construct whose SQL form answers otherwise is refused, the
//! refusal naming `--lenient`; with the option it is written in its
//! nearest form and a `warning:` line names what differs.

use std::io::Read;

fn main() {
    // (the help was read as the thing to translate: `--help` ended in
    // a refusal of a query or a statement. Lang's finding of
    // 2026-12-18.)
    const HELP: &str = concat!(
        "quarb2sql: translate a Quarb query to a SQL SELECT statement.\n",
        "\n",
        "usage: quarb2sql [--lenient] [QUERY]\n",
        "\n",
        "The query is the operand, or standard input where none is given. The\n",
        "statement goes to standard output, notes and warnings to standard error.\n",
        "  --lenient   write a construct that has no exact form in its nearest one, with a\n",
        "              warning that names what differs (without it such a one is refused)\n",
        "  -h, --help  this text",
    );
    if std::env::args().skip(1).any(|a| a == "--help" || a == "-h") {
        println!("{HELP}");
        return;
    }
    let mut lenient = false;
    let mut query = None;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--lenient" => lenient = true,
            _ if query.is_none() => query = Some(arg),
            _ => {
                eprintln!("usage: quarb2sql [--lenient] [QUERY]");
                std::process::exit(2);
            }
        }
    }
    let input = match query {
        Some(a) => a,
        None => {
            let mut s = String::new();
            std::io::stdin().read_to_string(&mut s).expect("stdin");
            s
        }
    };
    let result = if lenient {
        quarb_sql::export_lenient(&input)
    } else {
        quarb_sql::export(&input)
    };
    match result {
        Ok(t) => {
            for warning in &t.warnings {
                // the line `qua` prints for it, under its code
                eprintln!(
                    "{}",
                    quarb::Diagnostic::warning(
                        quarb::diagnostic::LENIENT_TRANSLATION,
                        "sql",
                        warning.clone()
                    )
                    .line()
                );
            }
            for note in &t.notes {
                eprintln!("note: {note}");
            }
            println!("{}", t.query);
        }
        // a worded refusal is the line `qua` prints for it
        Err(e) => {
            match e.not_translated() {
                Some((code, reason, takes)) => eprintln!(
                    "{}",
                    quarb::diagnostic::translator_refusal("sql", code, reason, takes, lenient)
                ),
                None => eprintln!("error: {e}"),
            }
            std::process::exit(1);
        }
    }
}
