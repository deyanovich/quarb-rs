//! The stdin slot of a library's command, and the count rule for it
//! (spec: The stdin slot; 0.79, the user's rulings of 2026-12-08,
//! AS180, and of 12-09, IM23: "agreed, a").
//!
//! After the plain pipe, and at the head of a field or an item of a
//! structure that stands right after one, the pipe fills the slot. A
//! call written with exactly as many operands as its function has
//! parameters is one operand over what it takes there, and its first
//! operand is its input: `| k:pow(3; 4)`. The count needs a signature
//! that closes and an input that is an operand's. A function of any
//! number of operands, and one whose input goes to an option, read
//! the pipe's value. After the aggregation pipe the same, the
//! context's stream in the pipe's place.
//!
//! In an operand position (the head of an expression that no pipe
//! precedes, a parenthesis, a push's body) the first operand fills
//! the slot when the operands reach the parameters, the seed
//! otherwise (ruling 2026-11-02), as before.
//!
//! Until 0.79 `| k:pow(3; 4)` was refused, and a call at the head of
//! a field was read as an operand position reads it: there a function
//! of any number of operands took its first operand for its input,
//! where it now takes the pipe's value with the rest.
//!
//! The library is written here, so that no Python is asked: each
//! command answers what it was handed.

use std::sync::Arc;

use quarb::library::{
    CommandLibrary, InputSlot, LibCall, LibFailure, OperandSpec, OptionSpec, Pipe, Synopsis,
};
use quarb::{QueryResult, Value};

const fn operand(name: &'static str, required: bool) -> OperandSpec {
    OperandSpec {
        name,
        doc: "",
        values: &[],
        required,
    }
}

const fn command(
    name: &'static str,
    operands: &'static [OperandSpec],
    options: &'static [OptionSpec],
    input: InputSlot,
) -> Synopsis {
    Synopsis {
        name,
        doc: "",
        pipes: Pipe::Both,
        operands,
        options,
        input,
        returns: "text",
    }
}

static COMMANDS: &[Synopsis] = &[
    // a closed signature of two parameters: `pow(x, y)`
    command(
        "pow",
        &[operand("x", true), operand("y", true)],
        &[],
        InputSlot::Operand(0),
    ),
    // a parameter with a default: `round_to(x, n=0)`
    command(
        "round_to",
        &[operand("x", true), operand("n", false)],
        &[],
        InputSlot::Operand(0),
    ),
    // any number of operands: `max(*args)`
    command("max", &[operand("...", false)], &[], InputSlot::Operand(0)),
    // one parameter and any number after it: `join(a, *paths)`
    command(
        "join",
        &[operand("a", true), operand("...", false)],
        &[],
        InputSlot::Operand(0),
    ),
    // no parameter: `time()`
    command("time", &[], &[], InputSlot::Operand(0)),
    // the input goes to an option: `tag(k, *, data)`
    command(
        "tag",
        &[operand("k", true)],
        &[OptionSpec {
            short: None,
            long: "data",
            takes_value: true,
            doc: "",
        }],
        InputSlot::Option("data"),
    ),
];

struct Told;

impl CommandLibrary for Told {
    fn prefix(&self) -> &str {
        "k"
    }

    fn commands(&self) -> &[Synopsis] {
        COMMANDS
    }

    fn call(&self, name: &str, call: LibCall) -> Result<Value, LibFailure> {
        let input = match &call.input {
            Some(v) => v.to_quarb(),
            None => "none".to_string(),
        };
        let operands: Vec<String> = call.operands.iter().map(Value::to_quarb).collect();
        Ok(Value::Str(format!(
            "{name}: input {input}, operands ({})",
            operands.join(", ")
        )))
    }
}

fn doc() -> quarb_json::JsonAdapter {
    quarb_json::JsonAdapter::parse(r#"{"n": 2}"#).unwrap()
}

fn run(q: &str) -> quarb::Result<Vec<String>> {
    let library: Arc<dyn CommandLibrary> = Arc::new(Told);
    let run = quarb::Run {
        libraries: vec![library],
        ..quarb::Run::ambient()
    };
    let out =
        quarb::Query::parse_with(q, &quarb::Defs::default(), &doc(), &run)?.run(&doc(), &run)?;
    Ok(match out.result {
        QueryResult::Values(vs) => vs.iter().map(Value::to_string).collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| format!("{n:?}")).collect(),
    })
}

fn one(q: &str) -> String {
    let v = run(q).unwrap_or_else(|e| panic!("{q}: {e}"));
    assert_eq!(v.len(), 1, "{q}: {v:?}");
    v.into_iter().next().unwrap()
}

fn refused(q: &str) -> String {
    match run(q) {
        Ok(v) => panic!("{q} answered {v:?}"),
        Err(e) => e.to_string(),
    }
}

#[test]
fn after_the_plain_pipe_the_pipe_fills_the_slot() {
    assert_eq!(one("= 2 | k:pow(3)"), "pow: input 2, operands (3)");
    assert_eq!(one("= 2 | k:round_to"), "round_to: input 2, operands ()");
    assert_eq!(
        one("= 2 | k:round_to(1)"),
        "round_to: input 2, operands (1)"
    );
    // the topic written out places the input by hand
    assert_eq!(
        one("= 2 | k:pow($_; 3)"),
        "pow: input none, operands (2, 3)"
    );
    // a function of any number of operands takes the pipe's value
    // with whatever is written
    assert_eq!(one("= 2 | k:max(3; 4)"), "max: input 2, operands (3, 4)");
    assert_eq!(one("= 2 | k:join(3; 4)"), "join: input 2, operands (3, 4)");
    // an input that goes to an option is no operand's
    assert_eq!(one("= 2 | k:tag(1)"), "tag: input 2, operands (1)");
}

#[test]
fn every_parameter_written_is_one_operand_over() {
    // the count: the first operand is the input, and the pipe's
    // value is left out (refused until 0.79)
    assert_eq!(one("= 2 | k:pow(3; 4)"), "pow: input none, operands (3, 4)");
    assert_eq!(
        one("= 2 | k:round_to(3.14; 1)"),
        "round_to: input none, operands (3.14, 1)"
    );
    // a function of no parameter is handed nothing
    assert_eq!(one("= 2 | k:time"), "time: input none, operands ()");
    // two over are refused with the signature
    let e = refused("= 2 | k:pow(3; 4; 5)");
    assert!(e.contains("'k:pow' takes 1 operand, 3 given"), "{e}");
    let e = refused("= 2 | k:time(1)");
    assert!(e.contains("'k:time' takes 0 operands, 1 given"), "{e}");
}

#[test]
fn the_head_of_a_field_is_read_as_the_stage_is() {
    assert_eq!(
        one("= 2 | %(p = k:pow(3); q = k:pow(3; 4); t = k:time)"),
        "%(p = \"pow: input 2, operands (3)\"; q = \"pow: input none, operands (3, 4)\"; \
         t = \"time: input none, operands ()\")"
    );
    // a function of any number of operands takes the pipe's value
    // there too (until 0.79 its first operand was its input)
    assert_eq!(
        one("= 2 | %(m = k:max(3; 4); j = k:join(3; 4))"),
        "%(m = \"max: input 2, operands (3, 4)\"; j = \"join: input 2, operands (3, 4)\")"
    );
    // a list of commands, and one nested in a field
    assert_eq!(
        one("= 2 | %(l = @(k:max(3; 4); k:pow(3)))"),
        "%(l = @(\"max: input 2, operands (3, 4)\"; \"pow: input 2, operands (3)\"))"
    );
    // an operator after the call takes its result
    assert_eq!(
        one("= 2 | %(p = k:pow(3) ++ \"!\")"),
        "%(p = \"pow: input 2, operands (3)!\")"
    );
    assert_eq!(
        one("= 2 | k:pow(3) ++ \"!\""),
        "pow: input 2, operands (3)!"
    );
}

#[test]
fn an_operand_position_reads_as_before() {
    // no pipe precedes: the first operand fills the slot when the
    // operands reach the parameters, the seed otherwise
    assert_eq!(one("= k:pow(3; 4)"), "pow: input none, operands (3, 4)");
    assert_eq!(one("= k:max(3; 4)"), "max: input none, operands (3, 4)");
    // a parenthesis, at the head of a field too
    assert_eq!(
        one("= 2 | %(m = (k:max(3; 4)); j = (k:join(3; 4)); p = (k:pow(3)))"),
        "%(m = \"max: input none, operands (3, 4)\"; j = \"join: input none, operands (3, 4)\"; \
         p = \"pow: input 2, operands (3)\")"
    );
    // a push's body
    assert_eq!(
        one("= 2 | .m(k:max(3; 4)) | $.m"),
        "max: input none, operands (3, 4)"
    );
}

#[test]
fn after_the_map_pipe_each_item_is_read_as_after_the_plain_pipe() {
    assert_eq!(
        one("= @(2; 5) $| k:pow(3) | %(l = $_)"),
        "%(l = @(\"pow: input 2, operands (3)\"; \"pow: input 5, operands (3)\"))"
    );
    // the count is taken there too
    assert_eq!(
        one("= @(2; 5) $| k:pow(3; 4) | %(l = $_)"),
        "%(l = @(\"pow: input none, operands (3, 4)\"; \"pow: input none, operands (3, 4)\"))"
    );
    assert_eq!(
        one("= @(2; 5) $| k:max(3; 4) | %(l = $_)"),
        "%(l = @(\"max: input 2, operands (3, 4)\"; \"max: input 5, operands (3, 4)\"))"
    );
}

#[test]
fn after_the_aggregation_pipe_the_count_is_taken_too() {
    assert_eq!(
        one("= @(1; 2) | ... @| k:pow(3)"),
        "pow: input @(1; 2), operands (3)"
    );
    // every parameter written: the first is the input and the
    // context's stream is left out, as a reducer's one operand more
    // is read there (AS201)
    assert_eq!(
        one("= @(1; 2) | ... @| k:pow(3; 4)"),
        "pow: input none, operands (3, 4)"
    );
    let e = refused("= @(1; 2) | ... @| k:pow(3; 4; 5)");
    assert!(e.contains("'k:pow' takes 1 operand, 3 given"), "{e}");
}
