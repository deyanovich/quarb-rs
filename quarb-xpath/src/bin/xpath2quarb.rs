//! `xpath2quarb` — translate an XPath 1.0 expression to a Quarb
//! query. The query goes to stdout; semantic-divergence notes go to
//! stderr.
//!
//! `--lenient` translates a construct with no exact Quarb
//! counterpart to the nearest one (a relative path, read from the
//! document root; `node()`, the elements) and names each divergence
//! in a `warning:` line on stderr; without it such a construct is
//! refused, the refusal naming the flag.

use std::io::Read;
use std::process::ExitCode;

fn main() -> ExitCode {
    // (the help was read as the thing to translate: `--help` ended in
    // a refusal of a query or a statement. Lang's finding of
    // 2026-12-18.)
    const HELP: &str = concat!(
        "xpath2quarb: translate an XPath 1.0 expression to a Quarb query.\n",
        "\n",
        "usage: xpath2quarb [--lenient] [XPATH]\n",
        "\n",
        "The expression is the operand, or standard input where none is given. The\n",
        "query goes to standard output, notes and warnings to standard error.\n",
        "  --lenient   write a construct that has no exact form in its nearest one, with a\n",
        "              warning that names what differs (without it such a one is refused)\n",
        "  -h, --help  this text",
    );
    if std::env::args().skip(1).any(|a| a == "--help" || a == "-h") {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    const USAGE: &str = "usage: xpath2quarb [--lenient] [XPATH]";
    let mut lenient = false;
    let mut xpath = None;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--lenient" => lenient = true,
            _ if xpath.is_none() => xpath = Some(arg),
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    // (the operand, or standard input where none is given, as the
    // five other translators take their text)
    let xpath = match xpath {
        Some(xpath) => xpath,
        None => {
            let mut s = String::new();
            if let Err(e) = std::io::stdin().read_to_string(&mut s) {
                eprintln!("error: standard input: {e}");
                return ExitCode::from(2);
            }
            s
        }
    };
    let result = if lenient {
        quarb_xpath::translate_lenient(&xpath)
    } else {
        quarb_xpath::translate(&xpath)
    };
    match result {
        Ok(tr) => {
            for warning in &tr.warnings {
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
            for note in &tr.notes {
                eprintln!("note: {note}");
            }
            println!("{}", tr.query);
            ExitCode::SUCCESS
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
            ExitCode::FAILURE
        }
    }
}
