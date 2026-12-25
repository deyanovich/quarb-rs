//! Environment commands: `ALIAS:name(operands; options)` run by the
//! environment the host mounted under the alias (spec: Environment
//! Commands). The text kinds frame as `sh` does: after `|` once per
//! thread, the topic's text on stdin and stdout (one trailing newline
//! trimmed) the value; after `@|` once over the context, one line
//! per thread on stdin and every stdout line a value, each carrying
//! the shared regulae.

use crate::pipeline::env::{CallFailure, Environment};
use crate::pipeline::*;

/// The call's operands and options as text, evaluated against
/// `node` under `scope`: the translation's text side. Each is one
/// argument word, framed as a value is on the program's input
/// ([`crate::pipeline::env::line_of`]): a structure as its JSON.
fn words<H: Host>(
    call: &FnCall,
    host: &H,
    ext: &H::Ext,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> (Vec<String>, Vec<(String, Option<String>)>) {
    use crate::pipeline::env::line_of;
    let text = |a: &Arg| -> Option<String> {
        match a {
            Arg::Lit(v) | Arg::Key(v) => Some(line_of(v)),
            Arg::Expr(e) => Some(line_of(&operand_scalar(host, ext, e, trace, scope))),
            Arg::Range(a, b) => Some(format!(
                "{}..{}",
                a.map(|n| n.to_string()).unwrap_or_default(),
                b.map(|n| n.to_string()).unwrap_or_default()
            )),
            Arg::Named { .. } | Arg::Opt { .. } | Arg::Pairs { .. } | Arg::Hole(_) => None,
        }
    };
    let operands: Vec<String> = call.args.iter().filter_map(text).collect();
    let options: Vec<(String, Option<String>)> = call
        .args
        .iter()
        .filter_map(|a| match a {
            Arg::Opt { name, value } => Some((
                name.clone(),
                value.as_ref().map(|v| match v {
                    Operand::Lit(l) => line_of(l),
                    e => line_of(&operand_scalar(host, ext, e, trace, scope)),
                }),
            )),
            _ => None,
        })
        .collect();
    (operands, options)
}

/// The mounted environment a call names, or the refusal.
fn environment_of(call: &FnCall) -> Option<(Environment, String)> {
    let (alias, name) = crate::pipeline::env::split_env(&call.name)?;
    match run_option(|o| o.environment(alias).cloned()) {
        Some(env) => Some((env, name.to_string())),
        None => {
            record_refusal(format!(
                "environment '{alias}' is not mounted; mount it from the command line \\
                 ('{alias}=exec:DIR', '{alias}=shell:', '{alias}=python:MODULE.py')"
            ));
            None
        }
    }
}

fn trim_one_newline(mut text: String) -> String {
    if text.ends_with('\n') {
        text.pop();
        if text.ends_with('\r') {
            text.pop();
        }
    }
    text
}

/// A library call's values: the operands in order (an expression
/// evaluating to several values is a list), the options by their
/// written names, and whether `$_` placed the input itself.
fn lib_values<H: Host>(
    call: &FnCall,
    host: &H,
    ext: &H::Ext,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> (Vec<Value>, Vec<(String, Option<Value>)>) {
    let eval = |e: &Operand| -> Value { operand_value(host, ext, e, trace, scope) };
    let operands: Vec<Value> = call
        .args
        .iter()
        .filter_map(|a| match a {
            Arg::Lit(v) | Arg::Key(v) => Some(v.clone()),
            Arg::Expr(e) => Some(eval(e)),
            Arg::Range(a, b) => Some(Value::list(vec![
                a.map(Value::Int).unwrap_or(Value::Null),
                b.map(Value::Int).unwrap_or(Value::Null),
            ])),
            Arg::Named { .. } | Arg::Opt { .. } | Arg::Pairs { .. } | Arg::Hole(_) => None,
        })
        .collect();
    let options = call
        .args
        .iter()
        .filter_map(|a| match a {
            Arg::Opt { name, value } => Some((
                name.clone(),
                value.as_ref().map(|v| match v {
                    Operand::Lit(l) => l.clone(),
                    e => eval(e),
                }),
            )),
            _ => None,
        })
        .collect();
    (operands, options)
}

/// What a node is to a library: the record of its name, its text
/// (`::`) and its properties — a snapshot the library sees as a
/// mapping, never a proxy into the arbor.
fn node_record<H: Host>(host: &H, ext: &H::Ext) -> Value {
    // A property named `text` fills the text field where the node
    // has no text of its own (a JSON object with a "text" member);
    // a node's own text always wins.
    // (the library's own read of the node's default projection,
    // the property with the empty name: no read of the query's, so
    // a node with no text is no slip to tell of)
    let mut text = host.property_of(ext, "").unwrap_or(Value::Null);
    let mut rest = Vec::new();
    for (k, v) in host.properties_of(ext) {
        if k == "text" {
            if matches!(text, Value::Null) {
                text = v;
            }
        } else if k != "name" {
            rest.push((k, v));
        }
    }
    let mut fields = vec![
        ("name".to_string(), host.node_scalar(ext)),
        ("text".to_string(), text),
    ];
    fields.extend(rest);
    Value::Record(fields.into())
}

/// `| LIB:name(…)` — a command library's command once per thread:
/// the topic the input (a node its record) unless `$_` places it.
fn lib_command<H: Host>(
    lib: &dyn crate::pipeline::library::CommandLibrary,
    name: &str,
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    let syn = match lib.resolve(name) {
        Ok(s) => s,
        Err(why) => {
            record_refusal(why);
            return Vec::new();
        }
    };
    let mut out = Vec::with_capacity(caps.len());
    let mut warned = false;
    for (i, mut c) in caps.into_iter().enumerate() {
        let scope = c.scope_at(i + 1, peers, outer);
        let ((operands, options), o) = capture(|| lib_values(call, host, &c.ext, trace, scope));
        // the syntax library builds like a node: a node reference, or
        // the cursor record standing at one, reaches it as the quarq
        // of the node's form (design paper: the constructors)
        let operands = if lib.prefix() == "syntax" {
            // `$_` placed as an operand is the thread's own node
            let positional = call
                .args
                .iter()
                .filter(|a| matches!(a, Arg::Lit(_) | Arg::Key(_) | Arg::Expr(_) | Arg::Range(..)));
            positional
                .zip(operands)
                .map(|(a, v)| match a {
                    Arg::Expr(Operand::Topic | Operand::Cursor) => host
                        .node_form(&c.ext)
                        .map(Value::quarq_form)
                        .unwrap_or_else(|| node_quarq(host, v)),
                    // a path operand reaches the nodes' forms, one
                    // quarq each (`syntax:node($_; /*:.b)` takes a
                    // list of quarqs; `syntax:node($_; ^/q//predicate)`
                    // the nodes themselves)
                    Arg::Expr(Operand::Rel {
                        steps,
                        anchor,
                        projection: None,
                    }) => {
                        let reached = crate::pipeline::run::out_of_row_reach(|| {
                            host.rel_threads(&c.ext, steps, anchor, None, trace, scope)
                        });
                        let forms: Vec<Value> = reached
                            .iter()
                            .filter_map(|(x, _, _)| host.node_form(x).map(Value::quarq_form))
                            .collect();
                        if reached.is_empty() {
                            node_quarq(host, v)
                        } else if forms.len() < reached.len() {
                            record_refusal(format!(
                                "syntax:{name}: a node the path reaches has no form (the expansion \
                                 root, a rest parameter or a data node); a child is a reflected \
                                 node or a quarq"
                            ));
                            Value::Null
                        } else {
                            Value::list(forms)
                        }
                    }
                    _ => node_quarq(host, v),
                })
                .collect()
        } else {
            operands
        };
        let takes = crate::pipeline::library::takes_input(syn, call, operands.len());
        let input = takes.then(|| match &c.topic {
            Some(t) => t.clone(),
            None => node_record(host, &c.ext),
        });
        let lib_call = crate::pipeline::library::LibCall {
            agg: false,
            input,
            operands,
            options: crate::pipeline::library::canonical_options(syn, options),
        };
        c.topic = Some(match lib.call(name, lib_call) {
            Ok(v) => v,
            // a constructor's refusal is the query's (design paper:
            // the constructors — refused naming the kind)
            Err(crate::pipeline::library::LibFailure::Failed(m)) if lib.prefix() == "syntax" => {
                record_refusal(format!("syntax:{name}: {m}"));
                Value::Null
            }
            Err(crate::pipeline::library::LibFailure::Failed(m)) => {
                // Null, as a failed shell command; the text once, on
                // the message channel.
                if !warned {
                    eprintln!("{}:{name}: {m}", lib.prefix());
                    warned = true;
                }
                Value::Null
            }
            Err(crate::pipeline::library::LibFailure::Unknown(m)) => {
                record_refusal(m);
                return Vec::new();
            }
        });
        let mut prov = c.prov.flat();
        prov.origins.union(&o);
        c.prov = prov;
        out.push(c);
    }
    out
}

/// `@| LIB:name(…)` — once over the context, the stream the input:
/// a returned list is one thread per element, a scalar one thread,
/// each carrying the shared regulae; a failed call refuses.
fn lib_agg_command<H: Host>(
    lib: &dyn crate::pipeline::library::CommandLibrary,
    name: &str,
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    let syn = match lib.resolve(name) {
        Ok(s) => s,
        Err(why) => {
            record_refusal(why);
            return Vec::new();
        }
    };
    let seed = seed_capsa(&caps, host);
    let scope = seed
        .scope_at(crate::pipeline::run::group_ordinal(), peers, outer)
        .of_group();
    let ((operands, options), o) = capture(|| lib_values(call, host, &seed.ext, trace, scope));
    let mut origins = o;
    for c in &caps {
        match &c.topic {
            Some(_) => origins.union(&c.prov.origins),
            None => origins.insert(host.origin_at(&c.ext)),
        }
    }
    let takes = crate::pipeline::library::takes_input(syn, call, operands.len());
    // A stream of one library value, table or list (the frame a
    // previous command built, a list literal) crosses as that value,
    // not as a list around it, so either pipe continues a chain and
    // `= @(1; 2) @| np:log` is the sample, not a one-row matrix.
    let input = takes.then(|| match caps.as_slice() {
        [one]
            if matches!(
                one.topic,
                Some(Value::Foreign(_) | Value::Table(_) | Value::List(_))
            ) =>
        {
            one.topic.clone().expect("matched")
        }
        _ => Value::list(
            caps.iter()
                .map(|c| match &c.topic {
                    Some(t) => t.clone(),
                    None => node_record(host, &c.ext),
                })
                .collect(),
        ),
    });
    let lib_call = crate::pipeline::library::LibCall {
        agg: true,
        input,
        operands,
        options: crate::pipeline::library::canonical_options(syn, options),
    };
    let value = match lib.call(name, lib_call) {
        Ok(v) => v,
        Err(f) => {
            record_refusal(format!("{}:{name}: {}", lib.prefix(), f.message()));
            return Vec::new();
        }
    };
    let register = shared_register(&caps);
    let items = match value {
        Value::List(_) => value.into_items().unwrap_or_default(),
        other => vec![other],
    };
    // The answers stand nowhere, as a built-in reducer's do (the
    // review of 2026-11-26, A1): they were built on the first input
    // thread's node, so `::year` after `@| sklearn:kmeans(…)` read
    // the first book beside every row.
    let node = host.unplaced_ext();
    items
        .into_iter()
        .map(|v| {
            Thread::reduced(
                node.clone(),
                register.clone(),
                Some(v),
                Prov::leaf(origins.clone()),
            )
        })
        .collect()
}

/// What a text environment reads of a thread, after either pipe: its
/// topic, or, where the thread stands on a node with nothing
/// projected, the node as its text (spec: Environments, the framing
/// of a text kind: "a scalar as its text, a record or a list as its
/// JSON on one line, a node as its text"). The node reached the
/// program as an empty line: `/books/*/title @| u:wc(-lc)` counted
/// three newlines and no title (the review of 2026-11-26, A7), and
/// after the plain pipe it reached it as the empty text until the
/// user's ruling of 2026-11-28 ("plain pipe and aggregation pipe
/// should agree").
fn text_topic<H: Host>(c: &Thread<H::Ext>, host: &H) -> Value {
    if c.topic.is_none() && host.node_form(&c.ext).is_none() && host.placed(&c.ext) {
        // (the command's own read of its topic's default
        // projection, told of nothing)
        return host.property_of(&c.ext, "").unwrap_or(Value::Null);
    }
    effective_topic(c, host)
}

/// `| ALIAS:name(…)` — once per thread, on the line the aggregation
/// pipe would hand the program for that thread ([`text_topic`],
/// [`crate::pipeline::env::line_of`]); a failed call yields null, an
/// unknown name refuses. `apply_command`'s arm.
pub(crate) fn env_command<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    if let Some(("graph", name)) = crate::pipeline::env::split_env(&call.name) {
        record_refusal(format!(
            "graph:{name} reads the context's nodes and the edges among them: write it after '@|' on a node context"
        ));
        return Vec::new();
    }
    // the engine's own syntax library (design paper: the
    // constructors), which every build carries
    if let Some(("syntax", name)) = crate::pipeline::env::split_env(&call.name) {
        let lib: &dyn crate::pipeline::library::CommandLibrary = &crate::syntax::construct::SYNTAX;
        return lib_command(lib, name, call, caps, host, trace, outer, peers);
    }
    // the engine's own text library: it is handed nodes, as `graph:`
    // is, and asks the source for the prose between them
    if let Some(("text", name)) = crate::pipeline::env::split_env(&call.name) {
        return crate::pipeline::textlib::command(name, call, caps, host, trace, outer, peers);
    }
    // A linked library's prefix wins over a mount of the same name
    // (the host refuses such a mount).
    if let Some((prefix, name)) = crate::pipeline::env::split_env(&call.name)
        && let Some(lib) =
            run_option(|o| o.libraries.iter().find(|l| l.prefix() == prefix).cloned())
    {
        return lib_command(lib.as_ref(), name, call, caps, host, trace, outer, peers);
    }
    let Some((env, name)) = environment_of(call) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(caps.len());
    for (i, mut c) in caps.into_iter().enumerate() {
        let scope = c.scope_at(i + 1, peers, outer);
        let ((mut operands, options), o) = capture(|| words(call, host, &c.ext, trace, scope));
        // Headless, the first operand is the stdin slot (spec: The
        // stdin slot): a text callee reads it on its standard input.
        // (the thread's own value is what the program read, unless
        // an operand filled the slot)
        let mut of_node = false;
        let input = if call.headless && !operands.is_empty() {
            operands.remove(0)
        } else {
            // What the aggregation pipe hands a program for this
            // thread, as one line (the user's rulings of 2026-11-28,
            // relayed by lang: "plain pipe and aggregation pipe
            // should agree", "Agreed, JSON on both pipes"): a scalar
            // as its text, a record or a list as its JSON, and for a
            // thread standing on a node with nothing projected the
            // node's text. (The record was handed in Quarb's
            // notation, and the node as the empty text, a node's
            // name being no value: `/books/*/title | u:tr(a-z; A-Z)`
            // answered three empty lines where `@|` answers the
            // titles.)
            of_node = c.topic.is_none();
            crate::pipeline::env::line_of(&text_topic(&c, host))
        };
        let argv = Environment::argv(&operands, &options);
        // (the node read is an origin of the answer, as after `@|`)
        let read = of_node.then(|| host.origin_at(&c.ext));
        c.topic = Some(match env.call(&name, &argv, &input) {
            Ok(text) => Value::Str(trim_one_newline(text)),
            Err(CallFailure::Failed(_)) => Value::Null,
            Err(CallFailure::Unknown(m)) => {
                record_refusal(m);
                return Vec::new();
            }
        });
        let mut prov = c.prov.flat();
        prov.origins.union(&o);
        if let Some(read) = read {
            prov.origins.insert(read);
        }
        c.prov = prov;
        out.push(c);
    }
    out
}

/// `@| ALIAS:name(…)` — once over the context: one line per thread on
/// stdin, every stdout line a thread carrying the shared regulae; a
/// failed call refuses, the whole stream having failed.
/// `apply_command`'s arm.
pub(crate) fn env_agg_command<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    if let Some((prefix, name)) = crate::pipeline::env::split_env(&call.name) {
        // the engine's own library: row-aligned over the context,
        // never a call over values (spec: The graph library)
        if prefix == "graph" {
            return graph_library_command(name, call, caps, host, trace, outer, peers);
        }
        if prefix == "syntax" {
            let lib: &dyn crate::pipeline::library::CommandLibrary =
                &crate::syntax::construct::SYNTAX;
            return lib_agg_command(lib, name, call, caps, host, trace, outer, peers);
        }
        if let Some(lib) =
            run_option(|o| o.libraries.iter().find(|l| l.prefix() == prefix).cloned())
        {
            return lib_agg_command(lib.as_ref(), name, call, caps, host, trace, outer, peers);
        }
    }
    let Some((env, name)) = environment_of(call) else {
        return Vec::new();
    };
    let seed = seed_capsa(&caps, host);
    let scope = seed
        .scope_at(crate::pipeline::run::group_ordinal(), peers, outer)
        .of_group();
    let ((operands, options), o) = capture(|| words(call, host, &seed.ext, trace, scope));
    let argv = Environment::argv(&operands, &options);
    let mut origins = o;
    for c in &caps {
        match &c.topic {
            Some(_) => origins.union(&c.prov.origins),
            None => origins.insert(host.origin_at(&c.ext)),
        }
    }
    // One line a thread, each with its end (spec: Environments, the
    // framing after `@|`). (The lines were joined, and the call ends
    // only a text that has no end: a last thread whose text is empty
    // lost its line, so three threads of empty text reached the
    // program as two lines and came back as two, `/books/* @| u:cat
    // @| count` answering 2; one such thread reached it as no line.)
    let input: String = caps
        .iter()
        .map(|c| crate::pipeline::env::line_of(&text_topic(c, host)) + "\n")
        .collect();
    let text = match env.call(&name, &argv, &input) {
        Ok(text) => text,
        Err(f) => {
            record_refusal(f.message().to_string());
            return Vec::new();
        }
    };
    let register = shared_register(&caps);
    // (no place after it, as after the library's command above)
    let node = host.unplaced_ext();
    text.lines()
        .map(|line| {
            Thread::reduced(
                node.clone(),
                register.clone(),
                Some(Value::Str(line.trim_end_matches('\r').to_string())),
                Prov::leaf(origins.clone()),
            )
        })
        .collect()
}

/// A node reference — or the cursor record `%(topic; position)`
/// standing at one, or a list of either — as the quarq of the
/// node's form, where the arbor is a reflected query; any other
/// value as it is.
fn node_quarq<H: Host>(host: &H, v: Value) -> Value {
    let of_node = |n: &crate::value::NodeRef| {
        host.node_form(&host.ext_at(crate::NodeId(n.id)))
            .map(Value::quarq_form)
    };
    match &v {
        Value::Node(n) => of_node(n).unwrap_or(v),
        Value::Record(r) => match r.get("position") {
            Some(Value::Node(n)) if r.get("topic").is_some() => of_node(n).unwrap_or(v),
            _ => v,
        },
        Value::List(items) if items.iter().any(|i| matches!(i, Value::Node(_))) => {
            Value::list(items.iter().map(|i| node_quarq(host, i.clone())).collect())
        }
        _ => v,
    }
}
