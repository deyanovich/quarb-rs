//! Expansions without braces in a double-quoted string (spec: String
//! Interpolation; the user's ruling of 2026-11-29, relayed by lang
//! with his words: "yes, "$.n" without braces, "$_" as well as
//! "$THREAD" etc, both for 0.75, together with ${.n}, deprecate
//! ${$.n}").
//!
//! As in the shell: `$.name` is a regula, `$_` the topic, `$THREAD`
//! and the other accessors their values; the braces delimit a name
//! and carry the operators, and in them a body that opens with a dot
//! is the regula. A `$` before anything else is literal.
//!
//! The braces hold a name without its dollar (the user's rulings of
//! 2026-11-29, relayed by lang: "${.2} should be the shorter
//! spelling, just like ${.n} is, and the double $ form should be
//! deprecated"; "There is no double $ form in the shell, all those
//! like "${$col}" should be deprecated, only "$col" and "${col}"
//! should remain"; "we might allow only the ${.2} form to avoid the
//! strings with prices in cents registering as capsa lookups"): a
//! regula by its ordinal, a parameter in scope, an accessor's word,
//! in a string's braces and in a quarq's. The topic and a capture
//! keep their dollar.
//!
//! Every answer and line here was taken from the engine's output.

use quarb::{ArborAdapter, NodeId, QueryResult, Value};

/// `/plays/*`: a title, an author and a count of lines.
struct Plays(Vec<Vec<(&'static str, Value)>>);

impl ArborAdapter for Plays {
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
            1 => Some("plays".to_string()),
            _ => Some("play".to_string()),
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

fn plays() -> Plays {
    let s = |text: &str| Value::Str(text.to_string());
    Plays(vec![
        vec![
            ("title", s("Antigone")),
            ("author", s("Sophocles")),
            ("lines", Value::Int(1353)),
        ],
        vec![
            ("title", s("Medea")),
            ("author", s("Euripides")),
            ("lines", Value::Int(1419)),
        ],
        vec![
            ("title", s("Electra")),
            ("author", s("Sophocles")),
            ("lines", Value::Int(1510)),
        ],
    ])
}

/// The answer on one line, and the lines the run was told.
fn told(q: &str) -> (String, Vec<String>) {
    let a = plays();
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
    let a = plays();
    match quarb::Query::parse(q, &a).and_then(|p| p.run(&a, &quarb::Run::default())) {
        Err(e) => e.to_string(),
        Ok(out) => panic!("{q} answered: {:?}", out.result),
    }
}

/// The query as the engine prints it back.
fn printed(q: &str) -> String {
    quarb::expand(q, &quarb::Defs::default()).unwrap_or_else(|e| panic!("{q}: {e}"))
}

#[test]
fn a_regula_is_spliced_without_braces() {
    assert_eq!(
        quiet(r#"/plays/* | .t(::title) | "play $.t.""#),
        "play Antigone. play Medea. play Electra."
    );
    // the name runs over letters, digits and underscores, a hyphen
    // counting only between two of them
    assert_eq!(
        quiet(r#"/plays/*[1] | .n-lines(::lines) | "$.n-lines- and $.n-lines.""#),
        "1353- and 1353."
    );
    assert_eq!(
        quiet(r#"/plays/*[1] | .t(::title) | "$.t$.t""#),
        "AntigoneAntigone"
    );
    // the braces delimit the name, and in them a body that opens
    // with a dot is the regula; they carry the operators
    assert_eq!(
        quiet(r#"/plays/* | .t(::title) | "${.t}_id""#),
        "Antigone_id Medea_id Electra_id"
    );
    assert_eq!(
        quiet(r#"/plays/*[1] | .t(::title) | "${.t:-none}""#),
        "Antigone"
    );
    assert_eq!(
        quiet(r#"/plays/*[1] | ."the title"(::title) | "${."the title"}""#),
        "Antigone"
    );
    // an escaped sign before one is the sign
    assert_eq!(quiet(r#"/plays/*[1] | .t(::title) | "\$$.t""#), "$Antigone");
    // a name no push made is refused as the regula written out is
    assert_eq!(
        refused(r#"/plays/*[1] | "$.nosuch""#),
        "parse error: no push '.nosuch' in the query; nothing is pushed (at character 15)"
    );
}

#[test]
fn the_topic_and_the_accessors_are_spliced_without_braces() {
    assert_eq!(
        quiet(r#"/plays/*::title | "<$_>""#),
        "<Antigone> <Medea> <Electra>"
    );
    assert_eq!(
        quiet(r#"/plays/*::title | "$THREAD: $_""#),
        "1: Antigone 2: Medea 3: Electra"
    );
    assert_eq!(quiet(r#"/plays/*["$ord" = "2"]::title"#), "Medea");
    // the word is read whole: a longer one is no accessor, and the
    // braces delimit the short one
    assert_eq!(quiet(r#"/plays/*[1]::title | "$_id""#), "$_id");
    assert_eq!(quiet(r#"/plays/*[1]::title | "${$_}id""#), "Antigoneid");
    assert_eq!(quiet(r#"/plays/*[1]::title | "$THREADS""#), "$THREADS");
    // an accessor is held to its place as it is written out
    assert_eq!(
        refused(r#"/plays/*[1] | "$ord""#),
        "parse error: '$ord' reads a bracket's condition or a map pipe around it, and none \
         encloses it here; the thread's ordinal is '$THREAD' (at character 15)"
    );
}

#[test]
fn a_sign_before_anything_else_is_literal() {
    // a word that is no accessor, a digit, a mark, a sign alone
    assert_eq!(
        quiet(r#"= "a $HOME f $5 g $$.m h $. i $ j $-""#),
        "a $HOME f $5 g $$.m h $. i $ j $-"
    );
    // escaped, an opener is its text; single quotes are verbatim
    assert_eq!(
        quiet(r#"= "cost \$.n and \$_ and \$THREAD""#),
        "cost $.n and $_ and $THREAD"
    );
    assert_eq!(
        quiet("/plays/*[1]::title | 'single $_ $.t'"),
        "single $_ $.t"
    );
}

#[test]
fn the_doubled_form_is_deprecated_and_told() {
    let (answer, line) = one_line(r#"/plays/*[1] | .t(::title) | "${$.t}""#);
    assert_eq!(answer, "Antigone");
    assert_eq!(
        line,
        "warning INTERPOLATION_DEPRECATED (${$.t}): '${$.t}' is deprecated: a regula is \
         spliced without the braces, '$.t', or with the dot alone inside them, '${.t}', where \
         a letter, a digit or an operator follows. Spell it another way: qua man \
         INTERPOLATION_DEPRECATED"
    );
    // a quoted name has the braces' form alone
    let (answer, line) = one_line(r#"/plays/*[1] | ."the title"(::title) | "${$."the title"}""#);
    assert_eq!(answer, "Antigone");
    assert!(
        line.contains(
            r#"is deprecated: a regula is spliced with the dot alone inside the braces, '${."the title"}'"#
        ),
        "{line}"
    );
    // the topic in braces is no doubled regula
    assert_eq!(quiet(r#"/plays/*[1]::title | "${$_}""#), "Antigone");
}

#[test]
fn a_regula_by_its_ordinal_stands_in_the_braces_alone() {
    assert_eq!(
        quiet(r#"/plays/*[1] | .t(::title) | .a(::author) | "${.2} wrote ${.1}""#),
        "Sophocles wrote Antigone"
    );
    // without braces it is a price's text
    assert_eq!(
        quiet(r#"/plays/*[1] | .t(::title) | .a(::author) | "$.2 and $.25""#),
        "$.2 and $.25"
    );
    // the operators after it, as after a name
    assert_eq!(
        quiet(r#"/plays/*[1] | .t(::title) | "${.1:-none} ${.t:-none}""#),
        "Antigone Antigone"
    );
    // a decimal in an expression is the number it was
    assert_eq!(quiet(r#"/plays/*[1] | .t(::title) | "${.5 * 2}""#), "1.0");
    assert_eq!(
        refused(r#"/plays/*[1] | .t(::title) | "${.3}""#),
        "parse error: no regula has the ordinal '.3'; the query pushes 1 value (at character 29)"
    );
    // the doubled forms answer as they did, and are told
    let (answer, line) = one_line(r#"/plays/*[1] | .t(::title) | .a(::author) | "${$.2}""#);
    assert_eq!(answer, "Sophocles");
    assert_eq!(
        line,
        "warning INTERPOLATION_DEPRECATED (${$.2}): '${$.2}' is deprecated: a regula by its \
         ordinal is spliced with the dot alone inside the braces, '${.2}'. Spell it another \
         way: qua man INTERPOLATION_DEPRECATED"
    );
    let (answer, line) = one_line(r#"/plays/*[1] | .t(::title) | "${$.t:-none}""#);
    assert_eq!(answer, "Antigone");
    assert_eq!(
        line,
        "warning INTERPOLATION_DEPRECATED (${$.t:-none}): '${$.t:-none}' is deprecated: before \
         an operator a regula stands with the dot alone inside the braces, '${.t:-none}'. \
         Spell it another way: qua man INTERPOLATION_DEPRECATED"
    );
    let (answer, line) = one_line(r#"/plays/*[1] | .t(::title) | "${$.1:-none}""#);
    assert_eq!(answer, "Antigone");
    assert_eq!(
        line,
        "warning INTERPOLATION_DEPRECATED (${$.1:-none}): '${$.1:-none}' is deprecated: before \
         an operator a regula by its ordinal stands with the dot alone inside the braces, \
         '${.1:-none}'. Spell it another way: qua man INTERPOLATION_DEPRECATED"
    );
    // an expression that reads a regula is no doubled name
    assert_eq!(
        quiet(r#"/plays/*[1] | .t(::title) | "${.t | upper} ${$.t | upper}""#),
        "ANTIGONE ANTIGONE"
    );
}

#[test]
fn a_parameter_in_scope_is_spliced_by_its_name() {
    assert_eq!(
        quiet(r#"def &f($col): | "$col: ${col}"; /plays/*[1] | &f("A")"#),
        "A: A"
    );
    // the name ends where a parameter's does: the longest head of
    // the word that is one, cut at a hyphen; an escaped sign and a
    // longer word are text
    assert_eq!(
        quiet(r#"def &f($col): | "$col-1 $col.txt \$col $colx $col"; /plays/*[1] | &f("A")"#),
        "A-1 A.txt $col $colx A"
    );
    assert_eq!(
        quiet(r#"def &f($first-name): | "$first-name $first-names $first"; /plays/*[1] | &f("A")"#),
        "A $first-names $first"
    );
    // outside the definition the word is the text it was
    assert_eq!(
        quiet(r#"def &f($col): | "$col"; /plays/*[1] | "$col costs $USD""#),
        "$col costs $USD"
    );
    // in a string inside a hole, and in a step's name
    assert_eq!(
        quiet(r#"def &f($col): | "${ "$col!" | upper }"; /plays/*[1] | &f("ab")"#),
        "AB!"
    );
    assert_eq!(
        quiet(r#"def &f($kind): /plays/"$kind"[2]::title; &f("play")"#),
        "Medea"
    );
    // a parameter wins over a command of its name
    assert_eq!(
        quiet(r#"def &f($upper): | "${upper}"; /plays/*[1]::title | &f("x")"#),
        "x"
    );
    assert_eq!(quiet(r#"/plays/*[1]::title | "${upper}""#), "ANTIGONE");
    // the operators after the name
    assert_eq!(
        quiet(r#"def &f($col): | "${col:-none} ${col:?}"; /plays/*[1] | &f("A")"#),
        "A A"
    );
    // the doubled forms are told
    let (answer, line) = one_line(r#"def &f($col): | "${$col}"; /plays/*[1] | &f("A")"#);
    assert_eq!(answer, "A");
    assert_eq!(
        line,
        "warning INTERPOLATION_DEPRECATED (${$col}): '${$col}' is deprecated: a parameter is \
         spliced without the braces, '$col', or without its dollar inside them, '${col}', \
         where a letter, a digit or an operator follows. Spell it another way: qua man \
         INTERPOLATION_DEPRECATED"
    );
    let (answer, line) = one_line(r#"def &f($col): | "${$col:-none}"; /plays/*[1] | &f("A")"#);
    assert_eq!(answer, "A");
    assert_eq!(
        line,
        "warning INTERPOLATION_DEPRECATED (${$col:-none}): '${$col:-none}' is deprecated: \
         before an operator a parameter stands without its dollar inside the braces, \
         '${col:-none}'. Spell it another way: qua man INTERPOLATION_DEPRECATED"
    );
    // in an expression a parameter is the operand it is anywhere,
    // and its bare name there is pointed at its dollar
    assert_eq!(
        quiet(r#"def &f($col): | "${$col | upper}"; /plays/*[1] | &f("ab")"#),
        "AB"
    );
    assert_eq!(
        refused(r#"def &f($col): | "${col | upper}"; /plays/*[1] | &f("ab")"#),
        "parse error: in '${col | upper}': parse error: 'col' is not a command; the parameter \
         is '$col' in an expression (its name alone stands only as the whole of an expansion's \
         braces, '${col}') (at character 33)"
    );
}

#[test]
fn a_macro_template_takes_the_same_forms_and_its_run_is_told() {
    // a macro's body runs while the query is parsed; the query's
    // run tells what its template was told
    for (q, lines) in [
        (r#"macro &step($n): ^ | "/plays/*[$n]::title"; &step(2)"#, 0),
        (
            r#"macro &step($n): ^ | "/plays/*[${n}]::title"; &step(2)"#,
            0,
        ),
        (
            r#"macro &step($n): ^ | "/plays/*[${$n}]::title"; &step(2)"#,
            1,
        ),
    ] {
        let (answer, told) = told(q);
        assert_eq!(answer, "Medea", "{q}");
        assert_eq!(told.len(), lines, "{q}: {told:?}");
    }
    let (answer, line) = one_line(r#"macro &step($n): ^ | "/plays/*[${$n}]::title"; &step(2)"#);
    assert_eq!(answer, "Medea");
    assert_eq!(
        line,
        "warning INTERPOLATION_DEPRECATED (${$n}): '${$n}' is deprecated: a parameter is \
         spliced without the braces, '$n', or without its dollar inside them, '${n}', where a \
         letter, a digit or an operator follows. Spell it another way: qua man \
         INTERPOLATION_DEPRECATED"
    );
    // a form spliced as its text
    assert_eq!(
        quiet(r#"macro &col($c): ^ | "/plays/*[1]$c"; &col(::title)"#),
        "Antigone"
    );
    // a quarq's template
    assert_eq!(
        quiet(r#"macro &t: ^ | .pt("Medea") | q(/plays/*[::title = ${.pt}]::author); &t"#),
        "Euripides"
    );
    let (answer, line) =
        one_line(r#"macro &t: ^ | .pt("Medea") | q(/plays/*[::title = ${$.pt}]::author); &t"#);
    assert_eq!(answer, "Euripides");
    assert_eq!(
        line,
        "warning INTERPOLATION_DEPRECATED (${$.pt}): '${$.pt}' is deprecated: in an expansion's \
         braces a regula stands with the dot alone, '${.pt}'. Spell it another way: qua man \
         INTERPOLATION_DEPRECATED"
    );
}

#[test]
fn the_braces_hold_an_accessor_and_a_quarq_the_same_names() {
    // an accessor's word alone in a string's braces
    assert_eq!(
        quiet(r#"/plays/*::title | "${THREAD}: $_""#),
        "1: Antigone 2: Medea 3: Electra"
    );
    assert_eq!(quiet(r#"/plays/*["${ord}" = "2"]::title"#), "Medea");
    let (answer, line) = one_line(r#"/plays/*["${$ord}" = "2"]::title"#);
    assert_eq!(answer, "Medea");
    assert_eq!(
        line,
        "warning INTERPOLATION_DEPRECATED (${$ord}): '${$ord}' is deprecated: an accessor is \
         spliced without the braces, '$ord', or without its dollar inside them, '${ord}', \
         where a letter, a digit or an operator follows. Spell it another way: qua man \
         INTERPOLATION_DEPRECATED"
    );
    // in an expression it is the operand it is anywhere
    assert_eq!(quiet(r#"/plays/*::title | "${$THREAD + 1}""#), "2 3 4");
    assert_eq!(
        refused(r#"/plays/*::title | "${THREAD + 1}""#),
        "parse error: in '${THREAD + 1}': parse error: 'THREAD' is not a command; the accessor \
         is '$THREAD' in an expression (its name alone stands only as the whole of an \
         expansion's braces, '${THREAD}') (at character 19)"
    );
    // the topic keeps its dollar; a lone underscore is the value it
    // was
    assert_eq!(
        quiet(r#"/plays/*[1]::title | "${$_} ${$_ | upper}""#),
        "Antigone ANTIGONE"
    );
    // a quarq's braces: a regula by name and by ordinal, an
    // accessor, a parameter
    assert_eq!(
        quiet(r#"/plays/*[1] | .t(::title) | q(${.t})"#),
        r#"q("Antigone")"#
    );
    assert_eq!(
        quiet(r#"/plays/*[1] | .t(::title) | q(${.1})"#),
        r#"q("Antigone")"#
    );
    assert_eq!(quiet(r#"/plays/* | q(${THREAD})"#), "q(1) q(2) q(3)");
    assert_eq!(
        quiet(r#"def &f($n): | q(${n} + 1); /plays/*[1] | &f(2)"#),
        "q((2 + 1))"
    );
    assert_eq!(
        quiet(r#"/plays/*[1]::title | q(${$_})"#),
        r#"q("Antigone")"#
    );
    for (q, answer, line) in [
        (
            r#"/plays/*[1] | .t(::title) | q(${$.t})"#,
            r#"q("Antigone")"#,
            "warning INTERPOLATION_DEPRECATED (${$.t}): '${$.t}' is deprecated: in an \
             expansion's braces a regula stands with the dot alone, '${.t}'. Spell it another \
             way: qua man INTERPOLATION_DEPRECATED",
        ),
        (
            r#"/plays/*[1] | .t(::title) | q(${$.1})"#,
            r#"q("Antigone")"#,
            "warning INTERPOLATION_DEPRECATED (${$.1}): '${$.1}' is deprecated: in an \
             expansion's braces a regula by its ordinal stands with the dot alone, '${.1}'. \
             Spell it another way: qua man INTERPOLATION_DEPRECATED",
        ),
        (
            r#"/plays/* | q(${$THREAD})"#,
            "q(1) q(2) q(3)",
            "warning INTERPOLATION_DEPRECATED (${$THREAD}): '${$THREAD}' is deprecated: in an \
             expansion's braces an accessor stands without its dollar, '${THREAD}'. Spell it \
             another way: qua man INTERPOLATION_DEPRECATED",
        ),
        (
            r#"def &f($n): | q(${$n} + 1); /plays/*[1] | &f(2)"#,
            "q((2 + 1))",
            "warning INTERPOLATION_DEPRECATED (${$n}): '${$n}' is deprecated: in an \
             expansion's braces a parameter stands without its dollar, '${n}'. Spell it \
             another way: qua man INTERPOLATION_DEPRECATED",
        ),
    ] {
        assert_eq!(one_line(q), (answer.to_string(), line.to_string()), "{q}");
    }
    // an expression in the braces keeps its operands' dollars
    assert_eq!(
        quiet(r#"def &f($n): | q(${$n * 2} + 1); /plays/*[1] | &f(2)"#),
        "q((4 + 1))"
    );
    // canonical text writes the doubled form as the name it reads
    assert_eq!(
        printed(r#"/plays/*[1] | .t(::title) | q(${$.t})"#),
        r#"/plays/*[1] | .t(::title) | q(${.t})"#
    );
    assert_eq!(
        printed(r#"/plays/* | q(${$THREAD})"#),
        r#"/plays/* | q(${THREAD})"#
    );
}

/// The dot alone in the braces is the top regula (the user's ruling
/// of 2026-11-29, relayed by lang, on `${.}` as the shorter spelling
/// of `${$.}`: "Yes, like the others"). It spliced a dot. Without
/// braces a sign and a full stop are text.
#[test]
fn the_dot_alone_in_the_braces_is_the_top_regula() {
    assert_eq!(
        quiet(r#"/plays/*[1]::title | . | upper | "${.} -> ${$_}""#),
        "Antigone -> ANTIGONE"
    );
    assert_eq!(
        quiet(r#"/plays/*[1]::title | . | upper | "$. -> $_""#),
        "$. -> ANTIGONE"
    );
    // the operators after it
    assert_eq!(
        quiet(r#"/plays/*[1]::title | . | "${.:-none}""#),
        "Antigone"
    );
    // the doubled form answers as it did, and is told
    let (answer, line) = one_line(r#"/plays/*[1]::title | . | upper | "${$.}""#);
    assert_eq!(answer, "Antigone");
    assert_eq!(
        line,
        "warning INTERPOLATION_DEPRECATED (${$.}): '${$.}' is deprecated: the top regula is \
         spliced with the dot alone inside the braces, '${.}'. Spell it another way: qua man \
         INTERPOLATION_DEPRECATED"
    );
    // a quarq's braces
    assert_eq!(
        quiet(r#"/plays/*[1]::title | . | q(${.})"#),
        r#"q("Antigone")"#
    );
    let (answer, line) = one_line(r#"/plays/*[1]::title | . | q(${$.})"#);
    assert_eq!(answer, r#"q("Antigone")"#);
    assert_eq!(
        line,
        "warning INTERPOLATION_DEPRECATED (${$.}): '${$.}' is deprecated: in an expansion's \
         braces the top regula stands with the dot alone, '${.}'. Spell it another way: qua man \
         INTERPOLATION_DEPRECATED"
    );
    // canonical text writes the dot form
    for q in [
        r#"/plays/*[1]::title | . | "${$.}""#,
        r#"/plays/*[1]::title | . | "${.}""#,
    ] {
        assert_eq!(printed(q), r#"/plays/*[1]::title | . | "${.}""#, "{q}");
    }
    // a regula counted back from the top keeps its dollar, untold
    assert_eq!(
        quiet(r#"/plays/*[1] | .(::title) | .(::author) | "${$..} ${$.-2}""#),
        "Antigone Antigone"
    );
}

#[test]
fn the_printer_writes_what_reads_back() {
    for (q, text) in [
        // without braces where nothing runs into the name
        (
            r#"/plays/*[1] | .t(::title) | "${.t}""#,
            r#"/plays/*[1] | .t(::title) | "$.t""#,
        ),
        (
            r#"/plays/* | .t(::title) | "play $.t.""#,
            r#"/plays/* | .t(::title) | "play $.t.""#,
        ),
        (
            r#"/plays/*[1]::title | "${$_}""#,
            r#"/plays/*[1]::title | "$_""#,
        ),
        (
            r#"/plays/*[1]::title | "${THREAD}""#,
            r#"/plays/*[1]::title | "$THREAD""#,
        ),
        // in braces where a letter follows, a regula in the dot form
        (
            r#"/plays/* | .t(::title) | "${.t}_id""#,
            r#"/plays/* | .t(::title) | "${.t}_id""#,
        ),
        (
            r#"/plays/*[1]::title | "${$_}id""#,
            r#"/plays/*[1]::title | "${$_}id""#,
        ),
        (
            r#"/plays/*[1] | .t(::title) | "${.t:-none}""#,
            r#"/plays/*[1] | .t(::title) | "${.t:-"none"}""#,
        ),
        // an accessor's word alone in its braces, a regula by its
        // ordinal there only (`"$.1"` is a price's text)
        (
            r#"/plays/*[1]::title | "${THREAD}th""#,
            r#"/plays/*[1]::title | "${THREAD}th""#,
        ),
        (
            r#"/plays/*[1] | .t(::title) | "${.1}""#,
            r#"/plays/*[1] | .t(::title) | "${.1}""#,
        ),
        (
            r#"/plays/*[1] | .t(::title) | "${.1:-none}""#,
            r#"/plays/*[1] | .t(::title) | "${.1:-"none"}""#,
        ),
        // the deprecated form as the regula it reads: one expansion
        // has one canonical spelling (it printed as it was written)
        (
            r#"/plays/*[1] | .t(::title) | "${$.t}""#,
            r#"/plays/*[1] | .t(::title) | "$.t""#,
        ),
        (
            r#"/plays/*[1] | .t(::title) | "${$.1}""#,
            r#"/plays/*[1] | .t(::title) | "${.1}""#,
        ),
        (
            r#"/plays/*[1] | .t(::title) | "${$.t:-none}""#,
            r#"/plays/*[1] | .t(::title) | "${.t:-"none"}""#,
        ),
        (
            r#"/plays/*[1]::title | "${$THREAD}""#,
            r#"/plays/*[1]::title | "$THREAD""#,
        ),
        // a text's sign that would open an expansion is escaped,
        // and any other stands
        (
            r#"= "cost \$.n and \$_ and \$THREAD""#,
            r#"= "cost \$.n and \$_ and \$THREAD""#,
        ),
        (
            r#"= "a $HOME f $5 g $$.m h $. i $ j $-""#,
            r#"= "a $HOME f $5 g $$.m h $. i $ j $-""#,
        ),
        (
            "/plays/*[1]::title | 'single $_ $.t'",
            r#"/plays/*[1]::title | "single \$_ \$.t""#,
        ),
    ] {
        assert_eq!(printed(q), text, "{q}");
        assert_eq!(printed(text), text, "{text}");
        // the same answer; the same lines too, but for the
        // deprecated form, whose telling is of the query as written
        // and not of the text that replaces it
        assert_eq!(told(q).0, told(text).0, "{q}");
        if q.contains("${$.") || q.contains("${$T") {
            assert_eq!(told(q).1.len(), 1, "{q}");
            assert!(told(text).1.is_empty(), "{text}");
        } else {
            assert_eq!(told(q).1, told(text).1, "{q}");
        }
    }
    // a value prints in the same form
    assert_eq!(quiet(r#"= @("x \$.n"; "z $5")"#), r#"@("x \$.n"; "z $5")"#);
}
