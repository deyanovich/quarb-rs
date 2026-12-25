//! Translate a SQL SELECT statement (argv or stdin) to a Quarb
//! query. Notes go to stderr, the query to stdout.
//!
//! `--lenient` is taken, as the other translators take it, and
//! changes nothing yet: what this bridge refuses has no near Quarb
//! construct to fall back to (or translates exactly, and is not
//! written).

use std::io::Read;

fn main() {
    // (the help was read as the thing to translate: `--help` ended in
    // a refusal of a query or a statement. Lang's finding of
    // 2026-12-18.)
    const HELP: &str = concat!(
        "sql2quarb: translate a SQL SELECT statement to a Quarb query.\n",
        "\n",
        "usage: sql2quarb [--lenient] [STATEMENT]\n",
        "\n",
        "The statement is the operand, or standard input where none is given. The\n",
        "query goes to standard output, notes to standard error.\n",
        "  --lenient   taken as the other translators take it (this one has no\n",
        "              nearest form to write yet)\n",
        "  -h, --help  this text",
    );
    if std::env::args().skip(1).any(|a| a == "--help" || a == "-h") {
        println!("{HELP}");
        return;
    }
    // the translators' common switch: no lenient form here yet
    let mut lenient = false;
    let mut statement = None;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--lenient" => lenient = true,
            _ if statement.is_none() => statement = Some(arg),
            // (a second operand was passed over in silence, where
            // the five other translators refuse one)
            _ => {
                eprintln!("usage: sql2quarb [--lenient] [STATEMENT]");
                std::process::exit(2);
            }
        }
    }
    let input = match statement {
        Some(a) => a,
        None => {
            let mut s = String::new();
            std::io::stdin().read_to_string(&mut s).expect("stdin");
            s
        }
    };
    match quarb_sql::translate(&input) {
        Ok(t) => {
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
