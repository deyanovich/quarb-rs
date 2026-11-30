//! Translate a Quarb query (argv or stdin) to an XPath 1.0 expression. Notes and
//! warnings go to stderr, the expression to stdout.
//!
//! A construct whose XPath form answers otherwise is refused, the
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
                eprintln!("usage: quarb2xpath [--lenient] [QUERY]");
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
        quarb_xpath::export_lenient(&input)
    } else {
        quarb_xpath::export(&input)
    };
    match result {
        Ok(t) => {
            for warning in &t.warnings {
                // the line `qua` prints for it, under its code
                eprintln!(
                    "{}",
                    quarb::Diagnostic::warning(
                        quarb::diagnostic::LENIENT_TRANSLATION,
                        "xpath",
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
                    quarb::diagnostic::translator_refusal("xpath", code, reason, takes, lenient)
                ),
                None => eprintln!("error: {e}"),
            }
            std::process::exit(1);
        }
    }
}
