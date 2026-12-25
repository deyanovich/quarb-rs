//! `jq2quarb` — translate a jq filter to a Quarb query. The query
//! goes to stdout; semantic-divergence notes go to stderr.
//!
//! By default the translation projects values (matching jq's value
//! output); `--nodes` leaves the result as a node query instead,
//! comparable with `jq 'path(...)'`.
//!
//! `--lenient` translates a construct with no exact Quarb
//! counterpart to the nearest one (`sort_by` and the other by-key
//! functions) and names each divergence in a `warning:` line on
//! stderr; without it such a construct is refused, the refusal
//! naming the flag.

use std::io::Read;
use std::process::ExitCode;

fn main() -> ExitCode {
    // (the help was read as the thing to translate: `--help` ended in
    // a refusal of a query or a statement. Lang's finding of
    // 2026-12-18.)
    const HELP: &str = concat!(
        "jq2quarb: translate a jq filter to a Quarb query.\n",
        "\n",
        "usage: jq2quarb [--nodes] [--lenient] [FILTER]\n",
        "\n",
        "The filter is the operand, or standard input where none is given. The\n",
        "query goes to standard output, notes and warnings to standard error.\n",
        "  --nodes     leave the result a query of nodes, where the default projects\n",
        "              their values as jq prints them\n",
        "  --lenient   write a construct that has no exact form in its nearest one, with a\n",
        "              warning that names what differs (without it such a one is refused)\n",
        "  -h, --help  this text",
    );
    if std::env::args().skip(1).any(|a| a == "--help" || a == "-h") {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    const USAGE: &str = "usage: jq2quarb [--nodes] [--lenient] [FILTER]";
    let mut nodes = false;
    let mut lenient = false;
    let mut filter = None;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--nodes" => nodes = true,
            "--lenient" => lenient = true,
            _ if filter.is_none() => filter = Some(arg),
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    // The six translators take their text alike: the operand, or
    // standard input where none is given, and a second operand is
    // refused with the usage line. This one and `xpath2quarb` read
    // no standard input and answered the usage line for it, and
    // `sql2quarb` passed over a second operand in silence.
    let filter = match filter {
        Some(filter) => filter,
        None => {
            let mut s = String::new();
            if let Err(e) = std::io::stdin().read_to_string(&mut s) {
                eprintln!("error: standard input: {e}");
                return ExitCode::from(2);
            }
            s
        }
    };
    let result = match (nodes, lenient) {
        (false, false) => quarb_jq::translate(&filter),
        (true, false) => quarb_jq::translate_nodes(&filter),
        (false, true) => quarb_jq::translate_lenient(&filter),
        (true, true) => quarb_jq::translate_nodes_lenient(&filter),
    };
    match result {
        Ok(tr) => {
            for warning in &tr.warnings {
                // the line `qua` prints for it, under its code
                eprintln!(
                    "{}",
                    quarb::Diagnostic::warning(
                        quarb::diagnostic::LENIENT_TRANSLATION,
                        "jq",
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
                    quarb::diagnostic::translator_refusal("jq", code, reason, takes, lenient)
                ),
                None => eprintln!("error: {e}"),
            }
            ExitCode::FAILURE
        }
    }
}
