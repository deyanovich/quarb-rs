//! `text:` — the text library (spec: The text library): the engine's
//! own, beside `graph:`. Its commands are handed NODES, the
//! positions of a text, and ask the source for the prose between
//! them ([`crate::ArborAdapter::prose_between`]); a linked library is
//! handed values and could not. Declared as a command library so the
//! gate checks a call against its synopsis and `qua man` lists it;
//! the call itself never reaches `call`: the pipeline runs a command
//! on each thread ([`command`]).
//!
//! The user's rulings of 2026-11-27, relayed by lang: "text:span in
//! this pin"; "text:span(start; end) is the same as *//<span>::,
//! where one form is based on milestones, and the other on the span
//! node"; "note that the end token is not included as the convention
//! is that the milestone points to the token following the position
//! it designates". And of the second command, to impl: "milestone-span
//! takes a node outside the tree, so it can take the sibling".

use crate::pipeline::library::{
    CommandLibrary, InputSlot, LibCall, LibFailure, OperandSpec, Pipe, Synopsis,
};
use crate::pipeline::*;
use crate::value::Value;

/// The library, one static the run options answer for the prefix.
pub struct TextLibrary;

pub static TEXT: TextLibrary = TextLibrary;

const SPAN: &str = "span";
const MILESTONE_SPAN: &str = "milestone-span";

const COMMANDS: &[Synopsis] = &[
    Synopsis {
        name: SPAN,
        doc: "the prose of a text between two positions, from the first up to the second: each a node that marks one, a token or a milestone, standing for the place just before the token it is or points at (a span's ->start and ->end, two milestones); what a span's own :: is of its two ends; null where the two are not two positions of one text in their order",
        pipes: Pipe::Plain,
        operands: &[
            OperandSpec {
                name: "start",
                doc: "where the stretch begins: a path with no projection (->start), a mark ($$.a) or an id anchor",
                values: &[],
                required: true,
            },
            OperandSpec {
                name: "end",
                doc: "where it stops, the token there left out: a path with no projection (->end), a mark or an id anchor",
                values: &[],
                required: true,
            },
        ],
        options: &[],
        input: InputSlot::Context,
        returns: "text",
    },
    Synopsis {
        name: MILESTONE_SPAN,
        doc: "the prose a milestone opens: from the token it points at up to the next milestone of its scheme and its unit, a page to the next page; to the end of the text from the last; the thread's own node, or the one a path names; null where the node is no milestone",
        pipes: Pipe::Plain,
        operands: &[OperandSpec {
            name: "milestone",
            doc: "the milestone the stretch begins at, where it is not the thread's own node: a path with no projection (^\\stephanus/43b), a mark or an id anchor",
            values: &[],
            required: false,
        }],
        options: &[],
        // (the thread's node where no operand names one: read by the
        // engine, as `text:span` reads its two. Declared with the
        // ordinary input slot, the gate refused an operand after a
        // pipe, the pipe having filled the slot)
        input: InputSlot::Context,
        returns: "text",
    },
];

impl CommandLibrary for TextLibrary {
    fn prefix(&self) -> &str {
        "text"
    }
    fn commands(&self) -> &[Synopsis] {
        COMMANDS
    }
    fn call(&self, name: &str, _call: LibCall) -> Result<Value, LibFailure> {
        // Reached only where the pipeline did not run the command on
        // a thread's node: after `@|`, or at the calculator.
        Err(LibFailure::Unknown(format!(
            "text:{name} reads the positions of a text: write it after '|' on a node context"
        )))
    }
}

/// `| text:span(START; END)`, `| text:milestone-span`: once per
/// thread, the positions resolved from the thread's node as a path
/// operand's nodes are, the prose asked of the source. A position is
/// one node: a path that reaches none, or several, names no one
/// place, and the answer is null.
pub(crate) fn command<H: Host>(
    name: &str,
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    let syn = match TEXT.resolve(name) {
        Ok(syn) => syn,
        Err(why) => {
            record_refusal(why);
            return Vec::new();
        }
    };
    let mut positions: Vec<&Operand> = Vec::new();
    for arg in &call.args {
        match arg {
            Arg::Expr(
                op @ Operand::Rel {
                    projection: None, ..
                },
            ) => positions.push(op),
            _ => {
                record_refusal(format!(
                    "text:{name} takes a position as a node: a path with no projection \
                     ('->start', '^\\stephanus/43b'), a mark ('$$.a') or an id anchor; the \
                     signature: {}",
                    syn.render("text")
                ));
                return Vec::new();
            }
        }
    }
    let fits = match name {
        SPAN => positions.len() == 2,
        _ => positions.len() <= 1,
    };
    if !fits {
        record_refusal(format!(
            "text:{name}: {} position{} given; the signature: {}",
            positions.len(),
            if positions.len() == 1 { "" } else { "s" },
            syn.render("text")
        ));
        return Vec::new();
    }
    let mut out = Vec::with_capacity(caps.len());
    for (i, mut c) in caps.into_iter().enumerate() {
        let scope = c.scope_at(i + 1, peers, outer);
        let reach = |op: &Operand| -> Vec<H::Ext> {
            let Operand::Rel {
                steps,
                anchor,
                projection: None,
            } = op
            else {
                return Vec::new();
            };
            crate::pipeline::run::out_of_row_reach(|| {
                host.rel_threads(&c.ext, steps, anchor, None, trace, scope)
            })
            .into_iter()
            .map(|(at, _, _)| at)
            .collect()
        };
        let prose = match positions.as_slice() {
            [start, end] => {
                let (from, to) = (reach(start), reach(end));
                match (from.as_slice(), to.as_slice()) {
                    ([a], [b]) => host.prose_between(a, Some(b)),
                    _ => None,
                }
            }
            [milestone] => match reach(milestone).as_slice() {
                [m] => host.prose_between(m, None),
                _ => None,
            },
            // (after a pipe, the thread's own node)
            _ => host.prose_between(&c.ext, None),
        };
        c.topic = Some(prose.map(Value::Str).unwrap_or(Value::Null));
        out.push(c);
    }
    out
}
