//! A key held after the reading colon (spec: Projection by the Glued
//! Colon; the user's rulings of 2026-11-29, relayed by lang with his
//! words: "Agreed, fill the gaps, including the computed key (e.g.
//! :(1 + 1) becomes :2), for 0.75", and of the interpolated name
//! "agreed, steps as well").
//!
//! What is held after the colon was a projector or nothing: a text
//! or a number in a regula was refused, the parentheses answered the
//! text itself, and no spelling read a property by a name held in a
//! value. Now a text or a number held is the key at the level the
//! colons write.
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
fn a_text_or_a_number_held_after_one_colon_is_the_fields_key() {
    // written out in parentheses: it answered the text itself
    assert_eq!(
        quiet(r#"= %(title = "Antigone"; lines = 1353):("title")"#),
        "Antigone"
    );
    assert_eq!(
        quiet(r#"= %(title = "Antigone"; lines = 1353):("ti" ++ "tle")"#),
        "Antigone"
    );
    // a number is a key, never an ordinal
    assert_eq!(quiet(r#"= %(a = 1; "2" = 5):(1 + 1)"#), "5");
    // held in a regula: it was refused
    assert_eq!(
        quiet(r#"= %(title = "Medea") | .k("title") | $_:$.k"#),
        "Medea"
    );
    assert_eq!(
        quiet(r#"= %(title = "Medea") | .k("title") | $_:($.k)"#),
        "Medea"
    );
    // on a list of records, each item's field, as a written key
    assert_eq!(quiet(r#"= @(%(a = 1); %(a = 2)):("a")"#), "@(1; 2)");
    // alone, the topic's field, as the leading `:name` reads it
    assert_eq!(
        quiet(r#"/plays/* | .k("author") | % | :$.k"#),
        "Sophocles Euripides Sophocles"
    );
    assert_eq!(
        quiet(r#"/plays/* | % | :("au" ++ "thor")"#),
        "Sophocles Euripides Sophocles"
    );
    // a key no record has is told as a written one is
    let (answer, line) = one_line(r#"= %(a = 1):("b")"#);
    assert_eq!(answer, "null");
    assert_eq!(
        line,
        "warning UNKNOWN_FIELD (:b): no record read here has the field 'b'; the fields there: a"
    );
    // a constructor keeps the texts in it, as it did
    assert_eq!(quiet(r#"= %(a = 1; b = 2):@(:a; "b")"#), r#"@(1; "b")"#);
    // and a projector held is applied, as it was
    assert_eq!(quiet("= %(a = 1) | .f(q(:a)) | $_:$.f"), "1");
}

#[test]
fn two_colons_read_the_property_of_the_held_name() {
    assert_eq!(quiet(r#"/plays/*::("title")"#), "Antigone Medea Electra");
    assert_eq!(quiet(r#"/plays/* | .k("lines") | ::$.k"#), "1353 1419 1510");
    assert_eq!(
        quiet(r#"/plays/* | .k("lines") | ::($.k)"#),
        "1353 1419 1510"
    );
    // in a condition, at a step and on the threads
    assert_eq!(
        quiet(r#"/plays/*[::("lines") > 1400]::title"#),
        "Medea Electra"
    );
    assert_eq!(
        quiet(r#"/plays/* | .k("author") @| [::$.k = "Sophocles"] | ::title"#),
        "Antigone Electra"
    );
    // after a step that carries a condition
    assert_eq!(
        quiet(r#"/plays/*[::lines > 1400]::("title")"#),
        "Medea Electra"
    );
    // glued to a path after a pipe, as at the query's head: the
    // colons were refused there as trailing input
    assert_eq!(
        quiet(r#"/plays | .k("title") | /*::$.k"#),
        "Antigone Medea Electra"
    );
    assert_eq!(
        quiet(r#"/plays | /*[2]::("au" ++ "thor") | upper"#),
        "EURIPIDES"
    );
    assert_eq!(quiet(r#"/plays | /*[1]:::("ident")"#), "null");
    // and it prints as the operand it is, which reads the same
    let once = printed(r#"/plays | .k("title") | /*::$.k"#);
    assert_eq!(once, r#"/plays | .k("title") | (/*::$.k)"#);
    assert_eq!(printed(&once), once);
    assert_eq!(quiet(&once), "Antigone Medea Electra");
    // three colons read the adapter's metadata of that name (these
    // rows carry none)
    assert_eq!(quiet(r#"/plays/*[1]:::("ident")"#), "null");
    // a name no node has is told as a written one is
    let (answer, line) = one_line("/plays/*[1]::(7 + 0)");
    assert_eq!(answer, "null");
    assert_eq!(
        line,
        "warning UNKNOWN_PROPERTY (::7): the one node read has no property '7'; its \
         properties: title, author, lines. Spell it another way: qua man UNKNOWN_PROPERTY"
    );
}

#[test]
fn a_double_quoted_key_interpolates() {
    assert_eq!(
        quiet(r#"/plays/* | .k("tit") | ::"${.k}le""#),
        "Antigone Medea Electra"
    );
    assert_eq!(quiet(r#"= %(a_id = 7) | .k("a") | $_:"${.k}_id""#), "7");
    assert_eq!(quiet(r#"= %(a_id = 7) | .k("a") | :"${.k}_id""#), "7");
    // a single-quoted name is taken verbatim
    let (answer, line) = one_line("/plays/*[1] | ::'${.k}'");
    assert_eq!(answer, "null");
    assert!(
        line.starts_with(
            "warning UNKNOWN_PROPERTY (::${.k}): the one node read has no property '${.k}'"
        ),
        "{line}"
    );
}

#[test]
fn what_is_no_key_and_no_projector_is_refused() {
    for (q, said) in [
        (
            r#"/plays/* | .k(true) | ::$.k"#,
            "refused: what is held after '::' is the key, a text or a number, and this is a \
             boolean",
        ),
        (
            r#"/plays/* | .k(@("title"; "lines")) | ::$.k"#,
            "refused: what is held after '::' is the key, a text or a number, and this is a list",
        ),
        // the colon projects and never runs: a quarq that computes,
        // held or written out in the parentheses (it ran there)
        (
            "= %(a = 1) | .f(q(:a + 1)) | $_:$.f",
            "refused: the colon projects; to run the quarq write v | &$.f (or v&$.f)",
        ),
        (
            "= %(a = 1):(q(:a + 1))",
            "refused: the colon projects; to run the quarq write v | &$.f (or v&$.f)",
        ),
        (
            "= %(a = 1) | .k(null) | $_:$.k",
            "refused: the colon projects, and the regula holds null with no projector and no \
             key in it; to run a quarq write v | &$.f",
        ),
        // two colons read a node
        (
            r#"/plays/*[1] | .r(::title) | $.r::("x")"#,
            "parse error: a key held after '::' or ':::' is read on a node: write it after a \
             path ('/row::($.k)') or alone for the current node ('::($.k)'); a record's field \
             by a held key takes one colon, 'v:($.k)' (at character 32)",
        ),
    ] {
        assert_eq!(refused(q), said, "{q}");
    }
}

#[test]
fn the_forms_print_back_and_read_the_same() {
    for (q, text) in [
        (
            r#"/plays/* | .k("lines") | ::$.k"#,
            r#"/plays/* | .k("lines") | ::$.k"#,
        ),
        // a regula in parentheses is the regula
        (
            r#"/plays/* | .k("lines") | ::($.k)"#,
            r#"/plays/* | .k("lines") | ::$.k"#,
        ),
        (
            r#"/plays/*[::("lines") > 1400]::title"#,
            r#"/plays/*[::("lines") > 1400]::title"#,
        ),
        (
            r#"/plays/* | .k("tit") | ::"${.k}le""#,
            r#"/plays/* | .k("tit") | ::"${.k}le""#,
        ),
        // glued to a path, the held key is the first command of the
        // pipeline, read on each of the path's nodes, and the
        // canonical text writes it after the pipe, as it writes
        // every chain of a branch that stands alone (the user's
        // ruling of 2026-12-08, AS177). Until then the path was an
        // operand read from the root's thread, and the query
        // printed as an expression head, `= /plays/*::("title")`.
        (r#"/plays/*::("title")"#, r#"/plays/* | ::("title")"#),
        (
            r#"/plays/*[1]:::("ident")"#,
            r#"/plays/*[1] | :::("ident")"#,
        ),
        // the leading colon is the topic's, written out
        (
            r#"/plays/* | % | :("au" ++ "thor")"#,
            r#"/plays/* | % | $_:("au" ++ "thor")"#,
        ),
        (
            r#"/plays/* | .k("author") | % | :$.k"#,
            r#"/plays/* | .k("author") | % | $_:$.k"#,
        ),
    ] {
        assert_eq!(printed(q), text, "{q}");
        assert_eq!(printed(text), text, "{text}");
        assert_eq!(told(q), told(text), "{q}");
    }
}
