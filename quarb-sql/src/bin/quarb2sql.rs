//! Translate a Quarb query (argv or stdin) to a SQL SELECT statement. Notes and
//! warnings go to stderr, the statement to stdout.
//!
//! A construct whose SQL form answers otherwise is refused, the
//! refusal naming `--lenient`; with the option it is written in its
//! nearest form and a `warning:` line names what differs.

use std::io::Read;

fn main() {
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
