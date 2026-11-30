//! Negation (spec: Predicates, the negation and the negative forms;
//! the user's rulings of 2026-11-28 and 2026-11-29, relayed by lang
//! with his words):
//!
//! - TIGHT BINDING: "Users will expect tight binding, and it's more
//!   intuitive to require the parenthesis [!(...)]". `!` takes the
//!   atom after it.
//! - THE BARE FORM IS TOLD: of `[!::age > 18]`, "I would not refuse
//!   it but give a warning" (`NEGATED_OPERAND`).
//! - THE WORD: "I would take .not. anywhere ! is taken."
//! - THE NEGATIVE FORMS: "all comparison operators should have a
//!   negative form as well"; "having !> as syntactic sugar ...
//!   (a !op b) === !(a op b)".
//!
//! Every answer and line here was taken from the engine's output.

use quarb::{AstAdapter, NodeId, QueryResult, Value};

/// `/people/*`: a name, an age that one of them lacks, and a flag
/// one of them carries.
struct People(Vec<Vec<(&'static str, Value)>>);

impl AstAdapter for People {
    fn root(&self) -> NodeId {
        NodeId(0)
    }
    fn children(&self, node: NodeId) -> Vec<NodeId> {
        match node.0 {
            0 => vec![NodeId(1)],
            1 => (0..self.0.len() as u64).map(|i| NodeId(i + 2)).collect(),
            _ => vec![],
        }
    }
    fn name(&self, node: NodeId) -> Option<String> {
        match node.0 {
            0 => None,
            1 => Some("people".to_string()),
            _ => Some("person".to_string()),
        }
    }
    fn parent(&self, node: NodeId) -> Option<NodeId> {
        match node.0 {
            0 => None,
            1 => Some(NodeId(0)),
            _ => Some(NodeId(1)),
        }
    }
    fn property(&self, node: NodeId, name: &str) -> Option<Value> {
        let row = self.0.get(node.0.checked_sub(2)? as usize)?;
        row.iter().find(|(k, _)| *k == name).map(|(_, v)| v.clone())
    }
    fn properties(&self, node: NodeId) -> Vec<(String, Value)> {
        match node.0.checked_sub(2).and_then(|i| self.0.get(i as usize)) {
            Some(row) => row
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
            None => vec![],
        }
    }
}

fn people() -> People {
    let s = |text: &str| Value::Str(text.to_string());
    People(vec![
        vec![("name", s("Elizabeth")), ("age", Value::Int(20))],
        vec![
            ("name", s("Darcy")),
            ("age", Value::Int(28)),
            ("heir", Value::Bool(true)),
        ],
        vec![("name", s("Lydia")), ("age", Value::Int(15))],
        vec![("name", s("Collins"))],
    ])
}

/// The answer on one line, and the lines the run was told.
fn told(q: &str) -> (String, Vec<String>) {
    let a = people();
    let out = quarb::Query::parse(q, &a)
        .unwrap_or_else(|e| panic!("{q}: {e}"))
        .run(&a, &quarb::Run::default())
        .unwrap_or_else(|e| panic!("{q}: {e}"));
    let answer = match out.result {
        QueryResult::Values(vs) => vs
            .iter()
            .map(Value::display_form)
            .collect::<Vec<_>>()
            .join(" "),
        QueryResult::Nodes(ns) => format!("{} nodes", ns.len()),
    };
    (answer, out.diagnostics.iter().map(|d| d.line()).collect())
}

/// The answer of a run that was told nothing.
fn quiet(q: &str) -> String {
    let (answer, lines) = told(q);
    assert!(lines.is_empty(), "{q}: {lines:?}");
    answer
}

/// The answer and the one line the run was told.
fn one_line(q: &str) -> (String, String) {
    let (answer, mut lines) = told(q);
    assert_eq!(lines.len(), 1, "{q}: {lines:?}");
    (answer, lines.remove(0))
}

fn refused(q: &str) -> String {
    let a = people();
    match quarb::Query::parse(q, &a).and_then(|p| p.run(&a, &quarb::Run::default())) {
        Err(e) => e.to_string(),
        Ok(out) => panic!("{q} answered: {:?}", out.result),
    }
}

/// The query as the engine prints it back.
fn printed(q: &str) -> String {
    quarb::expand(q, &quarb::Defs::default()).unwrap_or_else(|e| panic!("{q}: {e}"))
}

const TOLD: &str = "negates '::age' alone, '!' taking what stands right after it, and the \
                    comparison is made on that truth value: the comparison negated is written";

#[test]
fn a_negation_takes_the_atom_after_it() {
    // an atom: a flag, a negation, a parenthesized comparison
    assert_eq!(quiet("/people/*[!::heir]::name"), "Elizabeth Lydia Collins");
    assert_eq!(quiet("/people/*[!!::heir]::name"), "Darcy");
    assert_eq!(quiet("/people/*[!(::age > 18)]::name"), "Lydia Collins");
    assert_eq!(
        quiet("/people/*[!/x]::name"),
        "Elizabeth Darcy Lydia Collins"
    );
    // and nothing more of a conjunction, as before
    assert_eq!(quiet("/people/*[!::heir && ::age > 18]::name"), "Elizabeth");
    // written in parentheses it is a group, a boolean beside a
    // number, and nothing is told of what was written out
    assert_eq!(quiet("/people/*[(!::age) > 18]::name"), "");
}

#[test]
fn a_bare_negation_before_a_comparison_is_told() {
    // the comparison stands between the truth value of `::age`,
    // negated, and the number: it holds for nobody
    let (answer, line) = one_line("/people/*[!::age > 18]::name");
    assert_eq!(answer, "");
    assert_eq!(
        line,
        format!(
            "warning NEGATED_OPERAND (!::age > 18): '!::age > 18' {TOLD} '!(::age > 18)' or \
             '::age !> 18'. Spell it another way: qua man NEGATED_OPERAND"
        )
    );
    // the answer is the one the query asks for: the one person with
    // no age
    let (answer, line) = one_line("/people/*[!::age = true]::name");
    assert_eq!(answer, "Collins");
    assert!(
        line.contains(&format!(
            "'!::age = true' {TOLD} '!(::age = true)' or '::age != true'"
        )),
        "{line}"
    );
    // arithmetic that opens with the negation, and a chain, which
    // has the parenthesized form alone
    let (answer, line) = one_line("/people/*[!::age + 1 > 1]::name");
    assert_eq!(answer, "");
    assert!(
        line.contains(&format!(
            "'!::age + 1 > 1' {TOLD} '!(::age + 1 > 1)' or '::age + 1 !> 1'"
        )),
        "{line}"
    );
    let (answer, line) = one_line("/people/*[!::age < 20 < 30]::name");
    assert_eq!(answer, "");
    assert!(
        line.ends_with(&format!(
            "'!::age < 20 < 30' {TOLD} '!(::age < 20 < 30)'. Spell it another way: qua man \
             NEGATED_OPERAND"
        )),
        "{line}"
    );
    // a pattern comparison names the pattern's negative operator
    let (answer, line) = one_line("/people/*[!::name == (/^D/)]::name");
    assert_eq!(answer, "");
    assert!(
        line.contains("written '!(::name == (/^D/))' or '::name !== (/^D/)'"),
        "{line}"
    );
    // arithmetic alone on a negation is refused as arithmetic in
    // brackets is, with the parenthesized form
    assert_eq!(
        refused("/people/*[!::age + 1]::name"),
        "parse error: '[!::age + 1]' is arithmetic on a negation, '!' taking what stands right \
         after it alone: the arithmetic negated is written '[!(::age + 1)]' (at character 24)"
    );
}

#[test]
fn the_word_is_taken_wherever_the_mark_is() {
    // in a predicate, binding as the mark does
    assert_eq!(
        quiet("/people/*[.not. ::heir]::name"),
        "Elizabeth Lydia Collins"
    );
    assert_eq!(
        quiet("/people/*[.non. ::heir]::name"),
        "Elizabeth Lydia Collins"
    );
    assert_eq!(
        quiet("/people/*[.not. (::age > 18)]::name"),
        "Lydia Collins"
    );
    let (answer, line) = one_line("/people/*[.not. ::age > 18]::name");
    assert_eq!(answer, "");
    // the line quotes the negation as the query wrote it, the word
    // and not the sign canonical text writes for it
    assert_eq!(
        line,
        "warning NEGATED_OPERAND (.not. ::age > 18): '.not. ::age > 18' negates '::age' alone, \
         '.not.' taking what stands right after it, and the comparison is made on that truth \
         value: the comparison negated is written '.not. (::age > 18)' or '::age !> 18'. Spell it \
         another way: qua man NEGATED_OPERAND"
    );
    // at the head of an expression and where a command stands
    assert_eq!(quiet("= !true"), "false");
    assert_eq!(quiet("= .not. true"), "false");
    assert_eq!(quiet("= .not. (1 > 2)"), "true");
    assert_eq!(quiet("/people/*::age | !$_"), "false false false true");
    assert_eq!(quiet("/people/*::age | .not. $_"), "false false false true");
    // one operator, two spellings: the mark is what is printed
    assert_eq!(
        printed("/people/*[.not. ::heir]::name"),
        "/people/*[!::heir]::name"
    );
    assert_eq!(printed("= .not. true"), "= (!true)");
}

#[test]
fn every_ordering_has_a_negative_form() {
    // `a !op b` is `!(a op b)`: it holds wherever the ordering does
    // not, so it keeps the one with no age, whom the complement
    // leaves out
    assert_eq!(quiet("/people/*[::age !> 18]::name"), "Lydia Collins");
    assert_eq!(quiet("/people/*[!(::age > 18)]::name"), "Lydia Collins");
    assert_eq!(quiet("/people/*[::age <= 18]::name"), "Lydia");
    assert_eq!(
        quiet("/people/*[::age !< 20]::name"),
        "Elizabeth Darcy Collins"
    );
    assert_eq!(quiet("/people/*[::age >= 20]::name"), "Elizabeth Darcy");
    assert_eq!(quiet("/people/*[::age !<= 20]::name"), "Darcy Collins");
    assert_eq!(quiet("/people/*[::age !>= 20]::name"), "Lydia Collins");
    // a null and a pair with no order are among the cases
    assert_eq!(quiet("= null !< 1"), "true");
    assert_eq!(quiet(r#"= "a" !< 1"#), "true");
    assert_eq!(quiet("= 1 !>= 2"), "true");
    // in a chain, as any comparison operator
    assert_eq!(
        quiet("/people/*[15 !>= ::age !> 20]::name"),
        "Elizabeth Collins"
    );
    // the short comparison, where a value is judged
    assert_eq!(quiet("/people/*::age @| [!> 18]"), "15 null");
    assert_eq!(quiet("/people/*::age | !> 18"), "false false true true");
    // over a list it distributes as its ordering does, each answer
    // negated: the null item answers true, where `<=` answers false
    assert_eq!(quiet("= @(22; null; 38) !> 35"), "@(true; true; false)");
    assert_eq!(quiet("= @(22; null; 38) <= 35"), "@(true; false; false)");
    // printed as written, and read back the same
    for q in [
        "/people/*[::age !> 18]::name",
        "/people/*[::age !< 20]::name",
        "/people/*[::age !<= 20]::name",
        "/people/*[::age !>= 20]::name",
        "/people/*[!::age > 18]::name",
        "/people/*[!!::heir]::name",
        // negated arithmetic keeps its parentheses: bare, the
        // negation would take its first operand alone
        "/people/*[!(::age - 15)]::name",
        "/people/*[!(::age ?? 0)]::name",
    ] {
        assert_eq!(printed(q), q);
        assert_eq!(printed(&printed(q)), q);
    }
}

#[test]
fn a_negated_ordering_is_spaced_on_both_sides() {
    // glued to a name, the two characters are what they were: the
    // negation, then the sibling step (no following sibling)
    assert_eq!(quiet("/people/*[!>person]::name"), "Collins");
    for (q, said) in [
        (
            "/people/*[::age!> 18]::name",
            "parse error: '!>' is an operator and takes a space on both sides: write ' !> ' \
             (at character 16)",
        ),
        (
            "/people/*[::age !>18]::name",
            "parse error: '!>' is an operator and takes a space on both sides: write ' !> ' \
             (at character 17)",
        ),
        (
            "/people/*[::age!>= 18]::name",
            "lex error: '!>=' is an operator and takes a space on both sides: write ' !>= '",
        ),
        (
            "/people/*[::age !<=18]::name",
            "lex error: '!<=' is an operator and takes a space on both sides: write ' !<= '",
        ),
        // at a step the short comparison has no value to judge
        (
            "/people/*[!> 18]::age",
            "parse error: '[!> 18]' at a step: the short comparison compares a value, and a \
             step's member is a node. Name what is compared: '[:: !> 18]' (at character 16)",
        ),
    ] {
        assert_eq!(refused(q), said, "{q}");
    }
}

/// A bracket's condition takes the null default at its own level, as
/// an expression after a pipe does (the user's ruling of 2026-11-29,
/// relayed by lang: "the predicate reads what the pipe reads"). It
/// was read in a bracket only inside parentheses: `[::x ?? true]` and
/// `[!::x ?? true]` were parse errors, "expected ']' to close a
/// predicate", where `| !::x ?? true` answered.
#[test]
fn a_bracket_reads_the_null_default_as_a_pipe_does() {
    // a step's bracket: a missing age defaults
    assert_eq!(
        quiet("/people/*[::age ?? true]::name"),
        "Elizabeth Darcy Lydia Collins"
    );
    assert_eq!(
        quiet("/people/*[::age > 18 ?? true]::name"),
        "Elizabeth Darcy"
    );
    // the negation's truth value, defaulted, as after a pipe
    assert_eq!(
        quiet("/people/*[!::heir ?? false]::name"),
        "Elizabeth Lydia Collins"
    );
    assert_eq!(
        quiet("/people/* | !::heir ?? false"),
        "true false true true"
    );
    // the default's right side is the rest of the condition
    assert_eq!(
        quiet("/people/*[::heir ?? ::age < 18]::name"),
        "Darcy Lydia"
    );
    // the thread filter and a value's brackets read it too
    assert_eq!(
        quiet("/people/* @| [::age ?? false] | ::name"),
        "Elizabeth Darcy Lydia"
    );
    assert_eq!(quiet("/people/*::age @| @[$_ > 18 ?? true]"), "@(20; 28)");
    // it prints in parentheses, which read the same (a space after
    // the first: `((!` would open the node-id anchor)
    let once = printed("/people/*[!::heir ?? false]::name");
    assert_eq!(once, "/people/*[( (!::heir) ?? false)]::name");
    assert_eq!(printed(&once), once);
    assert_eq!(quiet(&once), "Elizabeth Lydia Collins");
}
