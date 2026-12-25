//! Whether a run tracks where its values were read (the user's
//! ruling of 2026-12-05, D18: tracking only when asked).
//!
//! Every value carried its origins through every command, asked for
//! or not: an allocation for each value read, a part for each field
//! of each record, a count for each row of a fold. A run that prints
//! its answer and nothing of where it came from paid for all of it.
//!
//! A run tracks where it is asked: by its door (the traced run a host
//! exports provenance from), by its host ([`crate::Run::track`]), or
//! by its own query. The rule for the query is TRACK UNLESS THIS PASS
//! PROVES IT UNNEEDED, since a miss is silent: a value would answer
//! no origin where it has one. The pass reads the query as it runs,
//! its definitions expanded, and asks for tracking where the query
//!
//! - reads a value's provenance (`:%provenance`, `:@provenance`,
//!   `:%origin`, `:@origin` after a value);
//! - calls the table command `#`: a table made of rows read whole
//!   takes its header from their file, and which records are such
//!   rows is told by their origins (ruling 2026-11-29);
//! - holds a quarq, applies one, or has an expansion: a template
//!   fills from the nodes its values came from, and a quarq that is
//!   applied may read anything, a held one from another line too;
//! - is headed by the session statement that asks for the
//!   provenance layer, `session(--prov) | …`.
//!
//! A write to the session's memory asks for nothing (the user's
//! ruling of 2026-12-08, AS178: "agreed, (b)"). The value is filed
//! with the origins it has: those of a run that was asked, and none
//! where none was (spec, Session Memory: "a value filed by a run that
//! tracked none has none, and a later run that asks does not bring
//! them back"). Until then this pass counted the push as a need, for
//! the sake of a later line that might read the stored value's
//! provenance, so every line of a notebook that files a value ran
//! tracked with nothing asked.
//!
//! The mark of a withheld property flows whether a run tracks or not
//! (spec: omitted data): it decides answers.
//!
//! `QUARB_TRACK=always` and `QUARB_TRACK=never` force the PASS's
//! answer for every run of the process (a door or a host that asks
//! is heard either way). They are for holding the pass to its rule:
//! a corpus run under `always`, which is how every run tracked until
//! 0.78, and run again with nothing set answers alike, or the pass
//! has missed a case. `never` is the floor, for a measure.

use crate::Value;
use crate::syntax::ast::visit::{Visitor, walk_call, walk_command, walk_elem, walk_operand};
use crate::syntax::ast::{Arg, Command, FnCall, Operand, PathElem, Query};

/// What the environment forces, read once.
fn forced() -> Option<bool> {
    static FORCED: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    *FORCED.get_or_init(|| match std::env::var("QUARB_TRACK").as_deref() {
        Ok("always") => Some(true),
        Ok("never") => Some(false),
        _ => None,
    })
}

/// Whether a run of `query` tracks its values' origins: `asked` by
/// its door or its host, else by what the query itself reads.
pub(crate) fn tracks(query: &Query, asked: bool) -> bool {
    asked || forced().unwrap_or_else(|| needs_origins(query))
}

/// Whether the query cannot be proven to run alike without its
/// values' origins.
pub(crate) fn needs_origins(query: &Query) -> bool {
    struct Asks(bool);
    impl Visitor for Asks {
        fn operand(&mut self, o: &Operand) {
            if matches!(
                o,
                Operand::ValueMeta { .. }
                    | Operand::Hole(_)
                    | Operand::Apply { .. }
                    | Operand::Lit(Value::Quarq(_))
            ) {
                self.0 = true;
            }
            walk_operand(self, o);
        }
        fn command(&mut self, c: &Command) {
            if matches!(
                c,
                Command::Hole { .. } | Command::Splice(_) | Command::SpliceAs { .. }
            ) {
                self.0 = true;
            }
            walk_command(self, c);
        }
        fn call(&mut self, c: &FnCall) {
            if c.name == "#"
                || c.args
                    .iter()
                    .any(|a| matches!(a, Arg::Lit(Value::Quarq(_))))
                // the session statement that asks for the layer, or
                // for a digest with every result, asks for this run
                // too, which it heads
                || (c.name == "session"
                    && c.args.iter().any(|a| {
                        matches!(a, Arg::Opt { name, value: None }
                            if name == "--prov"
                                || crate::EntryDigests::default().named(name).is_some())
                    }))
            {
                self.0 = true;
            }
            walk_call(self, c);
        }
        fn elem(&mut self, e: &PathElem) {
            if matches!(e, PathElem::Hole(_)) {
                self.0 = true;
            }
            walk_elem(self, e);
        }
    }
    let mut asks = Asks(false);
    asks.query(query);
    asks.0
}

#[cfg(test)]
mod tests {
    use super::needs_origins;

    fn needs(text: &str) -> bool {
        let tokens = crate::syntax::lexer::lex(text).expect("lexes");
        let query = crate::syntax::parser::parse(&tokens).expect("parses");
        needs_origins(&query)
    }

    /// A query that prints its answer and reads nothing of where it
    /// came from is proven to need no origins.
    #[test]
    fn a_plain_query_needs_none() {
        for q in [
            "/books/*::title",
            "/books/*[::year > 1700] | %(t = ::title; y = ::year)",
            "/row::n @| sum",
            "/row @|{.::g} %($.g; n = count)",
            "/books/* | .t(::title) | $.t ++ \"!\"",
            "/books/2:provenance",
            "/books/2:path",
            "/row::n @| @ | $_[1]",
            // a session statement that asks for no layer
            "session(--pretty=always) | /books/*::title",
            "session(--prov=off) | /books/*::title",
            "session(--node-digest=off) | /books/*::title",
            // the session's memory, written: a push asks for nothing
            // (AS178), and the value is filed with what the run has
            "/books/2::title | ,t",
            "/books/*::title @| @ | ,titles | count",
        ] {
            assert!(!needs(q), "{q}");
        }
    }

    /// What reads a value's provenance, what decides an answer by
    /// origins, and what may do either out of this pass's sight.
    #[test]
    fn what_asks_for_origins() {
        for q in [
            // a value's provenance, wherever it is read
            "/books/2::title | :%provenance",
            "/books/* | %(t = ::title; from = ::title:@provenance)",
            "/books/*[::title:%origin:command = 1]",
            "/row::n @| sum | .s | ((!$.s:%origin:id))",
            // the table command: the file's header for whole rows
            "/row | % @| @ | #",
            "/row @| #",
            // a push in a line that reads a provenance key: the key
            // asks, and the value is filed with its origins
            "/books/2::title | ,t | $,t:%provenance:path",
            // the statement that asks for the layer, for the run it
            // heads
            "session(--prov) | /books/*::title",
            "session(--precision=2 --prov) | /books/*::title",
            // and the one that asks for a digest with every result
            "session(--ancestry-digest) | /books/*::title",
            "session(--node-digest --subtree-digest) | /books/*::title",
        ] {
            assert!(needs(q), "{q}");
        }
    }
}
