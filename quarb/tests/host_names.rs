//! The host's names beside the session memory (the user's ruling of
//! 2026-12-01: a notebook's Python variable reads as `$,x` unless a
//! pushed name shadows it). The engine's half: a session read that
//! the memory does not answer asks the host; a pushed name wins; the
//! host's refusal is the run's; `%,` stays the session's own memory.

use quarb::{ArborAdapter, HostNames, NodeId, QueryResult, Value};
use std::cell::Cell;
use std::rc::Rc;

struct Bare;

impl ArborAdapter for Bare {
    fn root(&self) -> NodeId {
        NodeId(0)
    }
    fn children(&self, _node: NodeId) -> Vec<NodeId> {
        vec![]
    }
    fn name(&self, _node: NodeId) -> Option<String> {
        None
    }
    fn parent(&self, _node: NodeId) -> Option<NodeId> {
        None
    }
}

/// A notebook holding `limit = 3`, a function `f`, and nothing else;
/// it counts how often it is asked.
struct Notebook(Cell<usize>);

impl HostNames for Notebook {
    fn read(&self, name: &str) -> Option<Result<Value, String>> {
        self.0.set(self.0.get() + 1);
        match name {
            "limit" => Some(Ok(Value::Int(3))),
            "f" => Some(Err(
                "'$,f' reads a value and 'f' is a function of the notebook: call it as a command, '| py:f'"
                    .to_string(),
            )),
            _ => None,
        }
    }
    fn place(&self) -> &str {
        "the notebook"
    }
}

fn run(q: &str, run: &quarb::Run) -> Result<Vec<Value>, String> {
    let out = quarb::Query::parse_with(q, &quarb::Defs::default(), &Bare, run)
        .and_then(|query| query.run(&Bare, run))
        .map_err(|e| e.to_string())?;
    match out.result {
        QueryResult::Values(v) => Ok(v),
        QueryResult::Nodes(_) => Err("nodes".to_string()),
    }
}

fn session(host: Option<Rc<dyn HostNames>>) -> quarb::Run {
    quarb::Run {
        session: Some(quarb::session_memory()),
        host_names: host,
        ..Default::default()
    }
}

#[test]
fn a_name_the_memory_lacks_is_asked_of_the_host() {
    let nb = Rc::new(Notebook(Cell::new(0)));
    let r = session(Some(nb.clone()));
    assert_eq!(run("= $,limit + 1", &r).unwrap(), [Value::Int(4)]);
    assert_eq!(nb.0.get(), 1);
}

#[test]
fn a_pushed_name_wins_and_the_host_is_not_asked() {
    let nb = Rc::new(Notebook(Cell::new(0)));
    let r = session(Some(nb.clone()));
    run("= 10 | ,limit", &r).unwrap();
    assert_eq!(run("= $,limit + 1", &r).unwrap(), [Value::Int(11)]);
    assert_eq!(nb.0.get(), 0);
    // nothing of the host's is filed: the whole memory is the
    // session's own
    assert_eq!(
        run("= %,", &r).unwrap()[0].to_string(),
        run("= %(limit = 10)", &r).unwrap()[0].to_string()
    );
}

#[test]
fn the_hosts_refusal_is_the_runs() {
    let r = session(Some(Rc::new(Notebook(Cell::new(0)))));
    let e = run("= $,f", &r).unwrap_err();
    assert!(e.contains("'f' is a function of the notebook"), "{e}");
    assert!(e.contains("'| py:f'"), "{e}");
}

#[test]
fn a_miss_names_both_places() {
    let r = session(Some(Rc::new(Notebook(Cell::new(0)))));
    run("= 1 | ,a", &r).unwrap();
    let e = run("= $,nope", &r).unwrap_err();
    assert!(
        e.contains(
            "no value ',nope' in the session memory (it holds: a), and the notebook has no 'nope'; the capsa's regula is '$.nope'"
        ),
        "{e}"
    );
    // with no host the sentence is the one it was
    let alone = session(None);
    let e = run("= $,nope", &alone).unwrap_err();
    assert!(
        e.contains(
            "no value ',nope' in the session memory (it holds: nothing); the capsa's regula is '$.nope'"
        ),
        "{e}"
    );
}
