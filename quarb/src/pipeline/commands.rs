//! Part of the executor: see `pipeline/mod.rs`.

use crate::pipeline::*;
use crate::syntax::ast::IndexSpec;
use crate::syntax::parser::{PipeMode, command_mode_out};

/// The properties a command projects directly on the thread's node:
/// every `::name` operand in its expressions (a bare relative path
/// with no steps and a named projection).
fn projected_properties(command: &Command) -> Vec<String> {
    struct Props(Vec<String>);
    impl visit::Visitor for Props {
        fn operand(&mut self, o: &Operand) {
            if let Operand::Rel {
                steps,
                projection: Some(Projection::Property(Some(name))),
                anchor: Anchor::Current,
            } = o
                && steps.is_empty()
            {
                if !self.0.contains(name) {
                    self.0.push(name.clone());
                }
                return;
            }
            visit::walk_operand(self, o);
        }
        fn command(&mut self, s: &Command) {
            if !matches!(s, Command::Subcontext { .. }) {
                visit::walk_command(self, s);
            }
        }
    }
    let mut v = Props(Vec::new());
    v.command(command);
    v.0
}

/// Whether a command's expressions read the context (`@_`, `@@_`,
/// `#.*`, `##.*`; directly or through a pipe tail) — the trigger
/// for materializing the input snapshot. The node read (`X:.name`)
/// is not one: it reads the run's attachments, not the context.
/// Subcontext and push bodies are excluded: their commands get
/// contexts of their own.
pub(crate) fn command_reads_context(command: &Command) -> bool {
    struct Reads(bool);
    impl visit::Visitor for Reads {
        fn operand(&mut self, o: &Operand) {
            // (the two counts read the context as the lists do:
            // `$nthreads` the one `@_` lists here, `$NTHREADS` the
            // one at the top of the query)
            if matches!(
                o,
                Operand::Topics
                    | Operand::Positions { .. }
                    | Operand::Matrix { .. }
                    | Operand::CtxTable
                    | Operand::ThreadCount
                    | Operand::GroupCount
            ) {
                self.0 = true;
            } else {
                visit::walk_operand(self, o);
            }
        }
        fn command(&mut self, s: &Command) {
            match s {
                // a query body's commands get contexts of their own;
                // the predicates of its own path stand in this
                // command, and read this command's context
                // ([`Scope::context`])
                Command::Subcontext { body, .. } => {
                    for b in &body.branches {
                        for e in &b.steps {
                            self.elem(e);
                        }
                    }
                }
                _ => visit::walk_command(self, s),
            }
        }
        fn elem(&mut self, e: &PathElem) {
            if !matches!(
                e,
                PathElem::Push {
                    body: PushBody::Query(_),
                    ..
                }
            ) {
                visit::walk_elem(self, e);
            }
        }
    }
    // `$NTHREADS` is read from any depth: inside a subcontext's body,
    // a push's, a path read as an operand, it counts the context at
    // the top, which the command that holds the body stands in.
    struct Top(bool);
    impl visit::Visitor for Top {
        fn operand(&mut self, o: &Operand) {
            if matches!(o, Operand::ThreadCount) {
                self.0 = true;
            } else {
                visit::walk_operand(self, o);
            }
        }
    }
    let mut top = Top(false);
    top.command(command);
    if top.0 {
        return true;
    }
    let mut v = Reads(false);
    v.command(command);
    v.0
}

/// One field of a record — or of every record in a list, so a
/// group's member list reads elementwise; anything
/// else is null.
pub(crate) fn record_field(v: Value, name: &str) -> Value {
    match v {
        // A list column is read with the list sigil (spec: The
        // Table, "List columns": `:tags` on a list column is
        // refused, naming the other spelling).
        Value::Table(t)
            if t.holds_structures()
                && t.column_position(name)
                    .is_some_and(|j| t.list_column(j) == Some(true)) =>
        {
            record_refusal(crate::pipeline::run::list_column_read_plain(name));
            Value::Null
        }
        // A frame's column by name, as a list — on an indexed table
        // the record keyed by the labels (draft 166); a headerless
        // table has none.
        Value::Table(t) => match t.column_value(name) {
            Ok(v) => v,
            Err(why) => {
                record_refusal(why);
                Value::Null
            }
        },
        // null where the record has no such field; a name no record
        // of the run has is told of when it ends (UNKNOWN_FIELD)
        Value::Record(fields) => crate::value::ambient::read_field(&fields, name)
            .cloned()
            .unwrap_or(Value::Null),
        Value::List(items) => Value::list(
            items
                .iter()
                .cloned()
                .map(|item| record_field(item, name))
                .collect(),
        ),
        // a quarq's own core field (`:unq`), null for any other key
        Value::Quarq(q) => q.core_field(name).unwrap_or(Value::Null),
        // a value that holds no field: null, and a scalar read for
        // one is told when the run ends (NOT_A_RECORD)
        other => {
            crate::value::ambient::field_of_no_record(name, &other);
            Value::Null
        }
    }
}

/// The list read of a field, `:@name` (spec: The Table, "List
/// columns"): on a table its list column, the cells' lists in a
/// list (on an indexed table the record keyed by the labels, as any
/// column answers); on a record the list its field holds ("a
/// record's field that holds a list is read under either
/// spelling"); on a list of records the read of each. A column or a
/// field of single values is refused, naming the read without the
/// sigil; a column with no value in any row and a field that is
/// null or missing answer as the plain read does.
pub(crate) fn list_field(v: Value, name: &str) -> Value {
    match v {
        Value::Table(t) => match t.column_position(name) {
            Some(j) if t.list_column(j) == Some(false) => {
                record_refusal(crate::pipeline::run::single_column_read_as_list(name));
                Value::Null
            }
            _ => match t.column_value(name) {
                Ok(v) => v,
                Err(why) => {
                    record_refusal(why);
                    Value::Null
                }
            },
        },
        Value::Record(fields) => match crate::value::ambient::read_field(&fields, name) {
            None | Some(Value::Null) => Value::Null,
            Some(list @ Value::List(_)) => list.clone(),
            Some(_) => {
                let n = crate::syntax::unparse::name_text(name);
                let l = crate::syntax::unparse::list_name_text(name);
                record_refusal(format!(
                    "':@{l}' reads a list, and the field '{name}' holds a single value: its \
                     read is ':{n}'"
                ));
                Value::Null
            }
        },
        Value::List(items) => Value::list(
            items
                .iter()
                .cloned()
                .map(|item| list_field(item, name))
                .collect(),
        ),
        // a value that holds no field: null, and told when the run
        // ends (NOT_A_RECORD), under the read as it was written
        other => {
            crate::value::ambient::field_of_no_record(&format!("@{name}"), &other);
            Value::Null
        }
    }
}

/// The info of a spelling accepted beside its canonical form
/// (CANONICAL_FORM, ruling 2026-11-21): a condition after the plain
/// pipe is the thread filter, whose canonical spelling stands after
/// the aggregation pipe with the other selections of threads. Told
/// once per spelling, where infos are shown.
pub(crate) fn accepted_spelling(command: &Command) {
    if let Command::Filter(cond) = command {
        let bracket = format!("[{}]", crate::syntax::unparse::pred_expr(cond));
        crate::value::ambient::record_info_once(
            crate::diagnostic::CANONICAL_FORM,
            &format!("| {bracket}"),
            format!(
                "'| {bracket}' filters the threads; the canonical form is '@| {bracket}', \
                 beside '@| [n]' and '@| [a..b]'"
            ),
        );
    }
}

/// Whether a thread has no count of steps of its own after the
/// command: after an aggregation it stands for many paths (`$STEPS`,
/// ruling 2026-11-21, by the letter: every command of the
/// aggregation pipe and every fold, one that keeps each thread whole
/// included). Asked by both command loops, the pipeline's and the
/// one of a pipeline inside an expression: the second did not ask,
/// and `$STEPS` after `@| count` was refused at the top of the query
/// and answered inside parentheses.
pub(crate) fn ends_paths(command: &Command) -> bool {
    matches!(
        command,
        Command::Agg(_)
            | Command::AggPush { .. }
            | Command::AggRecord { .. }
            | Command::AggExpr(_)
            | Command::AggRecall(_)
            | Command::Fold { .. }
    )
}

/// Run `commands` in order: a pipeline's own, from the top of the
/// query (`top`, the commands numbered from `offset`) or inside a
/// body.
pub(crate) fn apply_commands<H: Host>(
    commands: &[Command],
    mode: PipeMode,
    offset: usize,
    top: bool,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    let stand = if top {
        Stand::Top { offset }
    } else {
        Stand::Body
    };
    run_commands(commands, mode, caps, host, trace, outer, stand)
}

/// Where a run of commands stands: what the one loop does beside
/// applying them.
pub(crate) enum Stand<'a, X: Attachment> {
    /// The query's own pipeline: its commands are numbered for the
    /// origins, the lineage is noted where the run records it, and a
    /// trailing `session(…)` that sets answers nothing.
    Top { offset: usize },
    /// A pipeline inside a body: a subcontext's, a held quarq's.
    Body,
    /// The pipe tail of an expression, `(expr | a | b)`, read on the
    /// thread of the scope it is written in. Its threads are values
    /// the query does not see as threads, so four rules are its own:
    ///
    /// - `default` is run where the head yielded nothing (an
    ///   unmatched path yields no value at all, which would starve
    ///   the one command that exists to replace an absence);
    /// - a command of the aggregation pipe handed one thread that
    ///   holds a list is told (LONE_LIST);
    /// - a scalar command's expression arguments, and an option's
    ///   expression value, are read on the enclosing thread, not on
    ///   the piped value: in `%(g = loglik(:a; :na; :b; :nb))` the
    ///   fields are the record's (the call form desugars to this
    ///   pipe);
    /// - only a row that came in as a node leaves as one: a command
    ///   over values that hands on a thread without a topic hands on
    ///   null.
    ///
    /// `seeded`: the tail's head is the seed, the topic of the
    /// command it is written in (`%(s = sum)`), where an expression
    /// stands there otherwise (`%(s = ($_ + 1 | sum))`).
    Tail {
        scope: Scope<'a, X>,
        ext: &'a X,
        seeded: bool,
    },
}

/// The one command loop (the review of 2026-11-23, pipeline R1).
/// The pipeline's loop and the loop of an expression's pipe tail
/// were two: each folded the mode, told the accepted spellings, took
/// its own group and numbers and applied the command, and each had
/// gained rules the other lacked (`$STEPS` after an aggregation was
/// refused at the top and answered inside parentheses until the
/// tail was given `lose_path`; it never ended a walk's facts). What
/// differs by where the run stands is in [`Stand`].
pub(crate) fn run_commands<H: Host>(
    commands: &[Command],
    mode: PipeMode,
    mut caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    stand: Stand<'_, H::Ext>,
) -> Vec<Thread<H::Ext>> {
    // The mode each command runs in is the parser's, folded along
    // the pipeline from the mode the slice enters in (spec:
    // Execution Modes): a push returns a thread to navigation mode
    // while its topic stays, so the mode is not the topic's presence.
    let mut mode = mode;
    // A tail seeded by the command the map pipe runs over an item
    // (`$| %(s = sum)`): its first command reads the item, by the
    // map pipe's rule. Asked before the tail takes its own ground,
    // which sets the map pipe's mark aside.
    let seeded_by_an_item = matches!(stand, Stand::Tail { seeded: true, .. })
        && crate::pipeline::run::items_of().is_some();
    let _own_head = crate::pipeline::run::own_head();
    // a run of commands reduces its own context: an enclosing fold's
    // group is not these commands' group
    let _own_ground = crate::pipeline::run::fresh_group();
    // and numbers its own threads, from one or from the place it was
    // handed
    let _own_numbers = crate::pipeline::run::own_numbers();
    // a tail's commands are read in the scope the expression is
    // written in
    let outer = match &stand {
        Stand::Tail { scope, .. } => Some(scope),
        _ => outer,
    };
    for (i, written) in commands.iter().enumerate() {
        crate::pipeline::run::head_of_item_is(seeded_by_an_item && i == 0);
        if let Stand::Top { offset } = stand {
            with_run(|s| s.command = (offset + i) as u32 + 1);
        }
        // the lineage for `@| threads`: the inputs before the step,
        // the step on every output after it (only when recording)
        let lineage = matches!(stand, Stand::Top { .. }) && crate::graph::threads::recording();
        let inputs: Vec<H::Ext> = if lineage {
            caps.iter().map(|c| c.ext.clone()).collect()
        } else {
            Vec::new()
        };
        accepted_spelling(written);
        let resolved;
        let mut command = written;
        let mut had_nodes = true;
        if let Stand::Tail { scope, ext, .. } = &stand {
            // Absence is `default`'s whole job: seed the null it
            // exists to replace, so `(a) | default$$.b` coalesces
            // missing paths too.
            if caps.is_empty() && matches!(written, Command::Func(c) if c.name == "default") {
                caps.push(Thread::<H::Ext> {
                    prov: Prov::default(),
                    register: scope.register.to_vec(),
                    topic: Some(Value::Null),
                    members: crate::thread::Members::None,
                    captured: scope.captured.cloned(),
                    ext: host.restate(scope, ext),
                });
            }
            // (a list held in one thread is one thread here, as at
            // the top level: `@|` aggregates the threads it is
            // handed. Until 0.73 an aggregating command opened such
            // a list into its items, an implicit spread no design
            // asked for; the spread is written, `(v | ... @| f)`,
            // and a reduction of the list itself rides the plain
            // pipe, `(v | f)`. Ruling 2026-11-22: "Retire it
            // inside 0.73".)
            // What the retired block met is told (LONE_LIST, the
            // same day's ruling: "yes inside parentheses"): the
            // command reads the one thread, and a query written
            // for the opened list would answer otherwise without
            // a word.
            // (the thread filter in its plain spelling too,
            // `(v | [cond])`: ruling 2026-11-24, "the same guard
            // and warning as `@| [cond]`")
            if matches!(
                written,
                Command::Agg(_) | Command::Select(_) | Command::Filter(_)
            ) && caps.len() == 1
                && let Some(Value::List(items)) = &caps[0].topic
            {
                use crate::value::ambient::LoneRead;
                // a library's command that rides the aggregation
                // pipe alone has no plain-pipe form for the warning
                // to name
                let agg_only = |call: &FnCall| {
                    crate::pipeline::env::split_env(&call.name).is_some_and(|(prefix, name)| {
                        crate::pipeline::run::run_option(|o| {
                            o.library(prefix)
                                .and_then(|lib| lib.resolve(name).ok())
                                .is_some_and(|syn| {
                                    matches!(syn.pipes, crate::pipeline::library::Pipe::Agg)
                                })
                        })
                    })
                };
                let read = match written {
                    Command::Select(_) | Command::Filter(_) => LoneRead::Selection,
                    Command::Agg(call) if agg_only(call) => LoneRead::SpreadOnly,
                    _ => LoneRead::Command,
                };
                crate::value::ambient::record_lone_list(
                    || crate::syntax::unparse::command(written),
                    read,
                    items,
                );
            }
            // A scalar command's expression arguments read the
            // enclosing thread, not the piped value: in
            // `%(g = loglik(:a; :na; :b; :nb))` the fields are
            // the record's, as `::alt` in `levenshtein(::name;
            // ::alt)` is the node's (the call form desugars to
            // this pipe, and the inner thread is not visible to
            // the query). An option's expression value reads the
            // same scope (`duration("…"; --to=:a)`: `:a` is the
            // record's, not the piped literal's).
            // (`map` keeps its arguments: the first is the body it
            // applies, `--to=` names its cells)
            let outer_expr = |a: &Arg| {
                matches!(a, Arg::Expr(_))
                    || matches!(a, Arg::Opt { value: Some(v), .. } if !matches!(v, Operand::Lit(_)))
            };
            if let Command::Func(call) = written
                && stdlib::known_scalar(&call.name)
                && !matches!(call.name.as_str(), "rec" | "record" | "map")
                && call
                    .args
                    .iter()
                    .any(|a| outer_expr(a) && !stdlib::names_columns(&call.name, a))
            {
                resolved = Command::Func(FnCall {
                    headless: false,
                    name: call.name.clone(),
                    args: call
                        .args
                        .iter()
                        .map(|a| match a {
                            // a column's name stays a name, as in
                            // the pipe itself
                            a if stdlib::names_columns(&call.name, a) => a.clone(),
                            Arg::Expr(e) => operand_read(&call.name, e, &mut |e| {
                                operand_scalar(host, ext, e, trace, *scope)
                            }),
                            Arg::Opt {
                                name,
                                value: Some(e),
                            } if !matches!(e, Operand::Lit(_)) => Arg::Opt {
                                name: name.clone(),
                                value: Some(Operand::Lit(operand_scalar(
                                    host, ext, e, trace, *scope,
                                ))),
                            },
                            other => other.clone(),
                        })
                        .collect(),
                });
                command = &resolved;
            }
            // Only a row that came in as a node can leave as one.
            had_nodes = caps.iter().any(|c| c.topic.is_none());
        }
        // A reduction that meets no thread inside a body keeps the
        // capsa of the thread the body started from (ruling
        // 2026-11-26): the scope the body is read in is that
        // thread's. At the top of a query there is no such thread.
        let starting = match (&stand, outer) {
            (Stand::Top { .. }, _) | (_, None) => None,
            (_, Some(scope)) => Some(scope.register)
                .filter(|register| caps.is_empty() && !register.is_empty() && ends_paths(command)),
        };
        // (a stage starts with no reading of its keys asked: the
        // `--as=` of a command around this pipeline is that
        // command's alone)
        caps = crate::value::with_key_reading(None, || match starting {
            Some(register) => crate::pipeline::run::with_starting_capsa(register, || {
                apply_command_in(command, mode, caps, host, trace, outer)
            }),
            None => apply_command_in(command, mode, caps, host, trace, outer),
        });
        // A call whose operands were read in the enclosing scope met
        // its warnings with the values in their place: NOT_A_VALUE
        // of `at = strptime(::stamp; "%m/%d/%Y")` printed the stamp's
        // text where the read was written. Where every answer is
        // null (the warning's own case, and no other pays for the
        // look), the warning recorded for the command is told by
        // the call as written, with the piped read.
        if !std::ptr::eq(command, written)
            && let Command::Func(call) = written
            && !caps.is_empty()
            && caps.iter().all(|c| matches!(c.topic, Some(Value::Null)))
            && let Some(piped) = piped_read(call)
        {
            crate::value::ambient::amend_unprojected(&call.name, "|", || {
                (crate::syntax::unparse::fn_call_text(call), piped)
            });
        }
        // A thread that read its members in the tail's scope
        // (`Members::OfScope`) and still stands for them after the
        // command is given them in hand, so the next command meets
        // what it always met. (A reducer, a keyed command and an
        // association leave no such thread.) Only the tail's first
        // command is handed such a thread: the seed is made for it.
        if i == 0
            && let Stand::Tail { scope, .. } = &stand
        {
            for c in &mut caps {
                if c.members_of_scope() {
                    c.members = crate::thread::Members::own(scope.members.to_vec());
                }
            }
        }
        if lineage {
            host.note_step(written, &inputs, &mut caps);
        }
        // An aggregate at the top level of the query: a value of it
        // that stands for many holds the text of the query before
        // the aggregate, which returns its data points (spec:
        // Provenance of a Value; AS109, `query`).
        if let Stand::Top { offset } = stand
            && ends_paths(command)
        {
            let mut text: Option<Option<std::sync::Arc<str>>> = None;
            let mut made = || {
                text.get_or_insert_with(|| {
                    crate::value::ambient::query_before(offset + i).map(Into::into)
                })
                .clone()
            };
            for c in &mut caps {
                c.prov.stamp_query(&mut made);
            }
        }
        mode = command_mode_out(command, mode);
        if ends_paths(command) {
            for c in &mut caps {
                c.ext.lose_path();
            }
        }
        // A walk's facts are in scope for the one command after it:
        // a navigation command's own walk (`| (->e)+`) is read by the
        // command that follows it, as the head's walk is.
        if !matches!(command, Command::Nav(_)) {
            for c in &mut caps {
                c.ext.end_walk();
            }
        }
        if !had_nodes {
            for c in &mut caps {
                if c.topic.is_none() {
                    c.topic = Some(Value::Null);
                }
            }
        }
        // a trailing `session(…)` that sets answers nothing, as a push
        // does (draft 166): no thread, so no line. At the end of the
        // query alone: a body that ends in one, a held quarq's or a
        // pipe tail's, hands its threads back to what follows it (the
        // review of 2026-11-10, pipeline F11b: `&$.f` over
        // `q(session(--precision=2))` ended the thread)
        if matches!(stand, Stand::Top { .. })
            && i + 1 == commands.len()
            && let Command::Func(call) = written
            && call.name == "session"
            && !session_settings(call).is_empty()
        {
            caps = Vec::new();
        }
    }
    caps
}

/// The mode a pipeline enters in, read off the threads it starts
/// from: a value head hands over topics (value mode), a node head
/// none (navigation mode). Right at a head only; further on the
/// parser's table decides (`apply_commands`).
pub(crate) fn start_mode<X: crate::thread::Attachment>(caps: &[Thread<X>]) -> PipeMode {
    if caps.iter().any(|c| c.topic.is_some()) {
        PipeMode::Value
    } else {
        PipeMode::Nav
    }
}

/// [`apply_command_in`] where the mode is not tracked: the inner
/// command of a wrapper, which runs as the wrapper's position has it.
/// The reading `--as=KIND` asks of a call, and the call without the
/// option; `None` where the call carries none. A word that is no
/// kind is a refusal naming the five.
fn key_reading_asked(call: &FnCall) -> Option<Result<(crate::value::KeyReading, FnCall), String>> {
    let at = call
        .args
        .iter()
        .position(|a| matches!(a, Arg::Opt { name, .. } if name == "--as"))?;
    let Arg::Opt { value, .. } = &call.args[at] else {
        unreachable!("the position of an option");
    };
    let kind = match value {
        Some(Operand::Lit(l)) => l.to_string(),
        Some(other) => crate::syntax::unparse::operand_text(other),
        None => String::new(),
    };
    Some(match crate::value::KeyReading::named(&kind) {
        Some(reading) => {
            let mut bare = call.clone();
            bare.args.remove(at);
            Ok((reading, bare))
        }
        None => Err(format!(
            "{}: --as takes a kind to read the texts among the keys as: number, instant, \
             version, auto or text, not '{kind}'",
            call.name
        )),
    })
}

pub(crate) fn apply_command<H: Host>(
    command: &Command,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    apply_command_in(command, PipeMode::Nav, caps, host, trace, outer)
}

/// Apply one pipeline command to the thread context.
pub(crate) fn apply_command_in<H: Host>(
    command: &Command,
    mode: PipeMode,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    apply_command_among(command, mode, caps, host, trace, outer, None)
}

/// [`apply_command_in`], on threads that are some of a context and
/// not all of it: `among` is that context's snapshot, which knows
/// their places ([`Peers::among`]). `None` where the threads are the
/// context.
fn apply_command_among<H: Host>(
    command: &Command,
    mode: PipeMode,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    among: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    // `--as=KIND` on a keyed command (spec: the keyed commands; the
    // user's ruling of 2026-11-29): the texts among its keys are read
    // as the kind while the command runs, and the command itself
    // runs as it is written without the option.
    if let Command::Func(call) | Command::Agg(call) = command
        && let Some(asked) = key_reading_asked(call)
    {
        let (reading, bare) = match asked {
            Ok(asked) => asked,
            Err(why) => {
                record_refusal(why);
                return Vec::new();
            }
        };
        let bare = match command {
            Command::Agg(_) => Command::Agg(bare),
            _ => Command::Func(bare),
        };
        return crate::value::with_key_reading(Some(reading), || {
            apply_command_among(&bare, mode, caps, host, trace, outer, among)
        });
    }
    // A command that orders or tells apart, as texts, values that
    // write numbers says so once (NUMBERS_AS_TEXT): it listens to the
    // keys it builds, and what a command inside it builds is that
    // command's.
    if let Command::Func(call) | Command::Agg(call) = command {
        let (out, met) = crate::value::listening_to_keys(|| {
            apply_command_inner(command, mode, caps, host, trace, outer, among)
        });
        let orders = matches!(
            call.name.as_str(),
            "sort" | "sort_by" | "top" | "bottom" | "min_by" | "max_by"
        );
        let told = match orders {
            true => met.ordered(),
            false => met.told_apart(),
        };
        if let Some((count, a, b, wrote)) = told {
            crate::value::ambient::record_as_texts(
                &crate::syntax::unparse::fn_call_text(call),
                orders,
                count,
                (a, b),
                wrote,
                None,
            );
        }
        return out;
    }
    // (a fold tells apart by its selector's values, the keys it
    // builds itself; the command it folds listens for its own)
    if let Command::Fold { regs, .. } = command {
        let (out, met) = crate::value::listening_to_keys(|| {
            apply_command_inner(command, mode, caps, host, trace, outer, among)
        });
        if let Some((count, a, b, wrote)) = met.told_apart() {
            crate::value::ambient::record_as_texts(
                &format!("@|{{{}}}", crate::syntax::unparse::fold_selector(regs)),
                false,
                count,
                (a, b),
                wrote,
                None,
            );
        }
        return out;
    }
    apply_command_inner(command, mode, caps, host, trace, outer, among)
}

/// Whether a command reads a thread's number (`$THREAD`, `$thread`,
/// `$ord`), at any depth: with [`command_reads_context`], what a
/// command that runs on some threads of its context needs that
/// context's snapshot for.
fn command_reads_a_number(command: &Command) -> bool {
    struct Reads(bool);
    impl visit::Visitor for Reads {
        fn operand(&mut self, o: &Operand) {
            if matches!(
                o,
                Operand::ThreadOrdinal | Operand::GroupOrdinal | Operand::LocalOrdinal
            ) {
                self.0 = true;
            } else {
                visit::walk_operand(self, o);
            }
        }
    }
    let mut reads = Reads(false);
    visit::Visitor::command(&mut reads, command);
    reads.0
}

/// How many threads stand before a command's thread `at` (from zero)
/// in its context: the base of a run of commands handed that thread
/// alone (`run::hand_ordinal_base`), which numbers it 1 in a
/// snapshot of its own.
fn threads_before<X: Attachment>(at: usize, peers: Option<&Peers<X>>) -> usize {
    crate::pipeline::run::ordinal_base() + peers.map_or(at, |p| p.place(at + 1) - 1)
}

/// The base of a road that is handed a command's thread `at` (from
/// zero) alone WITH the command's snapshot: the road numbers that
/// thread 1, and the scope reads the place of the snapshot's first
/// thread for it ([`Peers::place`]), so the base is what stands
/// between the two places.
fn base_beside<X: Attachment>(at: usize, peers: Option<&Peers<X>>) -> usize {
    crate::pipeline::run::ordinal_base() + peers.map_or(at, |p| p.place(at + 1) - p.place(1))
}

/// [`apply_command_among`] past the reading of the keys: the command
/// itself.
fn apply_command_inner<H: Host>(
    command: &Command,
    mode: PipeMode,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    among: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    // A NULL TOPIC IS NO LONE VALUE (the user's ruling AS233 of
    // 2026-12-10, (c), "every null"; spec: sec:lone-value): after
    // the plain pipe a command whose input is a list answers null
    // where the list is missing, and no warning is raised. So
    // `::tags | count` is null on a node that has no such property,
    // and a chain keeps the null, `::tags | sort | count`. (A null
    // was read as a list of one null and told with the lone values:
    // `count` answered 1, `any` false, `frequencies` the empty list.)
    // Under the map pipe an item is the command's topic, and a null
    // item answers null there as well: `@(@(1; 2); null) $| count`
    // is `@(2; null)` (lang's reading of the ruling, 2026-12-10).
    // Under the aggregation pipe a null topic is one of the topics
    // the command is handed, and does not come here. The threads
    // that hold null pass as they are, each in its place, and the
    // command runs on the others, which stay the threads they are
    // of this context: each keeps its number, and the context the
    // command reads holds the nulls too (`Peers::among`; spec:
    // "`$THREAD` is the thread's ordinal in the current context",
    // and of `$NTHREADS`, "the number of threads in the context").
    // The others were run as a context of their own, numbered from
    // one: `first($THREAD)` took one item of the second thread
    // where a null stood first (the review of 2026-12-17, commands
    // B1).
    //
    // THE SAME FOR A TABLE OR A RECORD (the user's ruling AS244 of
    // 2026-12-10): a command whose input is one answers null where
    // it is missing, `:meta | keys` on a record whose `meta` is
    // null, the records beside it answering their keys. Each of
    // them refused the null by its kind, and ended the run.
    // (The topics are looked at first: a run with no null among
    // them asks nothing of the command's row.)
    if let Command::Func(call) = command
        && caps.iter().any(|c| matches!(c.topic, Some(Value::Null)))
        && null_for_a_null_topic(call)
    {
        let null = |c: &Thread<H::Ext>| matches!(c.topic, Some(Value::Null));
        let marks: Vec<bool> = caps.iter().map(null).collect();
        // (the snapshot is taken where the command reads the context
        // or a thread's number, as the context's own is)
        let whole = (marks.iter().any(|null| !null)
            && (command_reads_context(command) || command_reads_a_number(command)))
        .then(|| {
            let places = marks
                .iter()
                .enumerate()
                .filter_map(|(at, null)| (!null).then_some(at + 1))
                .collect();
            Peers::among(caps.clone(), places)
        });
        let (nulls, rest): (Vec<_>, Vec<_>) = caps.into_iter().partition(null);
        let asked = rest.len();
        let answered = match rest.is_empty() {
            // (what a lone value's warning would have read is spent)
            true => {
                crate::value::ambient::take_lone_from();
                crate::value::ambient::take_call_form_told();
                Vec::new()
            }
            false => apply_command_inner(command, mode, rest, host, trace, outer, whole.as_ref()),
        };
        // one thread for each, as a command after the plain pipe
        // answers: each null back in its place. (A command that
        // answered otherwise keeps its threads together, the nulls
        // after them.)
        if answered.len() != asked {
            return answered.into_iter().chain(nulls).collect();
        }
        let (mut answered, mut nulls) = (answered.into_iter(), nulls.into_iter());
        return marks
            .into_iter()
            .filter_map(|null| match null {
                true => nulls.next(),
                false => answered.next(),
            })
            .collect();
    }
    // The context's snapshot (`@_`): materialized only when the command actually
    // reads the context (the scan is cheap; the clone is not). A
    // wrapper hands the command it wraps to a run of its own, which
    // takes the snapshot that command reads: the wrapper's own was
    // cloned and never passed on, one whole copy of the context for
    // every `$|` and every fold whose command reads `@_`.
    let wraps = matches!(
        command,
        Command::MapPipe(_)
            | Command::Repeat { .. }
            | Command::Attach { .. }
            | Command::Fold { .. }
            | Command::RowFold { .. }
    );
    let snapshot = (among.is_none() && !wraps && command_reads_context(command))
        .then(|| Peers::snapshot(caps.clone()));
    // (threads that are some of a context read that context's)
    let peers = among.or(snapshot.as_ref());
    // The properties this command projects (`::x`), read on every
    // thread's node: a remote host may fetch them for the whole
    // frontier first.
    let names = projected_properties(command);
    if !names.is_empty() {
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        host.prefetch(&caps, &names);
    }
    // a command whose input is a list, handed lone values after the
    // plain pipe, is told of them (a call that still holds a computed
    // operand comes here again when it is read)
    if let Command::Func(call) = command
        && !writes_a_computed_value(call)
    {
        lone_values_of_a_list_command(call, &caps, host);
    }
    match command {
        // A value a command takes once, written as an expression
        // (ruling 2026-11-24: "every operand that takes a number
        // takes an expression, read the way `sample` and `repeat`
        // already read it"): read before the command runs, and the
        // call that results held to the shape a written call is held
        // to. After the aggregation pipe one value serves the whole
        // context: an expression that reads nothing of a thread is
        // read once, any other on every thread, and the command is
        // refused where two threads disagree. (`first(1 + 1)` was
        // refused, or taken for no count: `bins(1 + 1)` answered ten
        // bins.)
        Command::Agg(call) if writes_a_computed_value(call) => {
            let read = values_for_the_context(call, &caps, host, trace, outer, peers)
                .and_then(|read| {
                    crate::syntax::parser::resolved_shape(&read, true).map(|()| read)
                });
            match read {
                Ok(read) => apply_command_in(&Command::Agg(read), mode, caps, host, trace, outer),
                Err(why) => {
                    record_refusal(why);
                    Vec::new()
                }
            }
        }
        // After the plain pipe each thread reads its own: `| ::v |
        // first(::n)` is the first n of each row's list. Where every
        // thread reads the same, the command runs once over them, as
        // it does written. (`sample`, `shuffle`, `combinations` and
        // `permutations` read theirs where they run, each thread
        // with its own random stream: `agg_as_func_command`.)
        Command::Func(call)
            if writes_a_computed_value(call)
                && !matches!(
                    call.name.as_str(),
                    "sample" | "shuffle" | "combinations" | "permutations"
                ) =>
        {
            // A value that reads nothing of a thread is one value for
            // all of them, and is read once: a number, arithmetic, a
            // sub-query from the root (the user, 2026-11-24: "OK for
            // reading root sub-query once only"). Each thread read it
            // for itself, the sub-query once for each thread of the
            // context, and the command then ran once all the same.
            if let Some(first) = caps.first()
                && no_computed_value_reads_a_thread(call)
            {
                let read = with_values_read(call, &mut |e| {
                    as_one(eval_operand(
                        host,
                        &first.ext,
                        e,
                        trace,
                        first.scope_unnumbered(peers, outer),
                    ))
                });
                return match crate::syntax::parser::resolved_shape(&read, false) {
                    Ok(()) => apply_command_among(
                        &Command::Func(read),
                        mode,
                        caps,
                        host,
                        trace,
                        outer,
                        among,
                    ),
                    Err(why) => refuse_all::<H>(caps, &why),
                };
            }
            let read: Vec<FnCall> = caps
                .iter()
                .enumerate()
                .map(|(at, c)| {
                    with_values_read(call, &mut |e| {
                        as_one(eval_operand(
                            host,
                            &c.ext,
                            e,
                            trace,
                            c.scope_at(at + 1, peers, outer),
                        ))
                    })
                })
                .collect();
            let text = crate::syntax::unparse::fn_call_text;
            if let Some(first) = read.first()
                && read.iter().all(|r| text(r) == text(first))
            {
                return match crate::syntax::parser::resolved_shape(first, false) {
                    Ok(()) => apply_command_among(
                        &Command::Func(first.clone()),
                        mode,
                        caps,
                        host,
                        trace,
                        outer,
                        among,
                    ),
                    Err(why) => refuse_all::<H>(caps, &why),
                };
            }
            caps.into_iter()
                .zip(read)
                .enumerate()
                .flat_map(|(at, (c, read))| {
                    if let Err(why) = crate::syntax::parser::resolved_shape(&read, false) {
                        return refuse_all::<H>(vec![c], &why);
                    }
                    // the thread keeps its number in the context
                    crate::pipeline::run::hand_ordinal_base(threads_before(at, peers));
                    let _own = crate::pipeline::run::own_numbers();
                    apply_command_in(&Command::Func(read), mode, vec![c], host, trace, outer)
                })
                .collect()
        }
        // The gate again, where the command would run: the scan
        // before evaluation is the early refusal, this is the one
        // no query shape can walk around.
        // An environment command: the host's namespace under the
        // alias runs it (`sh:tr`, `go:mytool`), per thread or over
        // the context by the control operator.
        Command::Func(call) if crate::pipeline::env::split_env(&call.name).is_some() => {
            env_command(call, caps, host, trace, outer, peers)
        }
        Command::Agg(call) if crate::pipeline::env::split_env(&call.name).is_some() => {
            env_agg_command(call, caps, host, trace, outer, peers)
        }
        // `@| sum(--of=::n)` — the option's expression is read on
        // each thread in turn, as a key is, and the reduction runs
        // over the results (draft 164): the threads carry the results
        // as their topics into the reduction's own arm.
        Command::Agg(call) if call.of_expr().is_some() => {
            let expr = call.of_expr().expect("checked");
            let caps = of_values(expr, caps, host, trace, outer, peers);
            apply_command(&Command::Agg(call.without_of()), caps, host, trace, outer)
        }
        // A call of the plain pipe and a call of the aggregation pipe,
        // each by its name: `plain_command`, `aggregating_command`.
        Command::Func(call) => {
            // A command applied to threads that stand on nodes with
            // nothing projected answers of those nodes, and each
            // value it makes has the node of its thread as its
            // origin at this command (spec: Provenance of a Value,
            // "Every read of a node at a command … records that
            // coordinate on the value the command produces"). Until
            // 0.78 such a value had none: `/books/2 | type |
            // :@origin` was empty, for 27 commands of lang's sweep
            // of 2026-12-04 (count, describe, join, rows, default,
            // the n-grams, …). A value that kept origins of its own
            // keeps those.
            // `session` reads no node, the one command of the
            // inventory that takes nothing (`null → record`): the
            // record of the settings has no origin, where it had the
            // root's (lang's finding of 2026-12-07).
            let on_nodes = call.name != "session"
                && !caps.is_empty()
                && caps.iter().all(|c| unprojected(c, host));
            let mut out = plain_command(call, command, caps, host, trace, outer, peers);
            if on_nodes {
                for c in &mut out {
                    if c.topic.is_some()
                        && c.prov.origins.is_empty()
                        && c.prov.parts.is_empty()
                        && host.placed(&c.ext)
                    {
                        let at_node = host.origin_at(&c.ext);
                        c.prov = Prov::leaf(Origins::at(at_node.position, at_node.command));
                    }
                }
            }
            out
        }
        Command::Agg(call) => {
            aggregating_command(call, command, caps, host, trace, outer, peers)
        }
        // `%%(...)` — the named register view enriched with the
        // given fields: register fields first (the `%.` layout),
        // the args after in written order, an arg overriding a
        // register field that shares its name.
        Command::RecordWith(call) => record_with_command(call, caps, host, trace, outer, peers),
        // The map pipe: the inner command runs once per element
        // of the topic, per thread — threads unchanged, the list
        // reassembled (an expanding inner command flattens). Inside,
        // `$_` is the element and `@_` reads the element-context.
        // `.v(body){N}` — the iteration loop: the push
        // applied round after round, every round a command of its own
        // (its own snapshot, so each thread reads the previous
        // round's values); exactly N rounds for `{N}`, else at least
        // `min` and on until a round repoints no name and changes
        // no topic, or `max` (the quantifier bound when open).
        Command::Repeat {
            command: inner,
            min,
            max,
        } => repeat_command(inner, min, max, caps, host, trace, outer),
        // `.:name(body)` — the attaching push (spec: Attached
        // Regulae): the push it wraps runs as itself, then the
        // regula it pushed is attached to each thread's node; the
        // attachments commit when the command ends, so the body's
        // reads saw the previous command's.
        Command::Attach {
            name,
            command: inner,
        } => attach_command(name.as_deref(), inner, caps, host, trace, outer),
        Command::MapPipe(inner) => map_pipe_command(inner, caps, host, trace, outer),
        // `t |{:k} command` — the fold over the rows.
        Command::RowFold {
            keys,
            command: inner,
        } => row_fold_command(keys, inner, caps, host, trace, outer),
        // The spread: fork a list topic into one thread per
        // element; null forks to nothing, a non-list scalar passes
        // through, a record passes whole. The outer form `...?`
        // differs in one case: where the plain spread would fork
        // to nothing, it emits ONE thread with a null topic — the
        // row survives its empty side (OPTIONAL MATCH).
        Command::Spread { outer } => caps
            .into_iter()
            .flat_map(|c| {
                let mut values = match c.topic.clone() {
                    Some(l @ Value::List(_)) => l.into_items().unwrap_or_default(),
                    Some(Value::Null) | None => Vec::new(),
                    Some(other) => vec![other],
                };
                let was_list = matches!(c.topic, Some(Value::List(_)));
                if *outer && values.is_empty() {
                    values.push(Value::Null);
                }
                let provs: Vec<Prov> = (0..values.len())
                    .map(|i| {
                        if was_list {
                            c.prov.item(i)
                        } else {
                            c.prov.clone()
                        }
                    })
                    .collect();
                values.into_iter().zip(provs).map(move |(v, prov)| c.with_topic(Some(v), prov))
            })
            .collect(),
        // A navigation command: resume navigation from each thread's
        // node (or from `^` / its `(name)` mark), registers and
        // marks carried forward — the pipeline spelling of a path
        // continuation. The parser admits it only in navigation
        // mode, so no live topic is dropped here. Steps behave
        // exactly as in the path: same predicate scope law (no
        // capsa of their own), same group/breadcrumb machinery,
        // same (node, register) dedup as a branch union.
        Command::Nav(branch) => {
            // A path written with no anchor after an aggregation pipe
            // has no node to step from: it goes on from the root, and
            // says so (ruling 2026-11-06). A path the query anchors,
            // `^/…` or a mark, says from where itself and is quiet
            // (the user's ruling of 2026-11-26, "no warning on
            // explicit ^": it warned of the very spelling that names
            // the root).
            // The expression head's thread has no node either, and
            // its path goes on from the root by the head's own rule
            // (spec: Expression Head, "until the query navigates"):
            // no restart, and nothing to say.
            if branch.anchor == Anchor::Current
                && caps
                    .iter()
                    .any(|c| host.node_ref(&c.ext).is_none() && !host.at_head(&c.ext))
            {
                crate::value::ambient::record_diagnostic(crate::diagnostic::Diagnostic::warning(
                    crate::diagnostic::NAVIGATION_RESTARTED,
                    "pipeline",
                    "navigation restarted from the root after the aggregation pipe: the \
                     context stood on no node",
                ));
            }
            crate::pipeline::run::out_of_row_reach(|| {
                host.navigate(branch, caps, trace, outer, peers)
            })
        }
        // Push the topic onto the register — or, in a node context
        // (no topic), MARK the node: `.name` is `.name($$_)`, a
        // reference to the position pushed as a regula like any
        // value (spec: The Capsa, one memory, one name pool).
        Command::Push(name) => caps
            .into_iter()
            .map(|mut c| {
                let (value, prov) = match c.topic.clone() {
                    None => match host.node_ref(&c.ext) {
                        Some(r) => (r, Prov::at(host.origin_at(&c.ext).position, command_now())),
                        None => return c,
                    },
                    Some(topic) => (topic, c.prov.clone()),
                };
                c.register.push(Reg {
                    prov,
                    site: host.origin_at(&c.ext),
                    placed: host.placed(&c.ext),
                    name: name.clone(),
                    value,
                });
                c
            })
            .collect(),
        // Evaluate the sub-expression from each node, reduce to a
        // scalar, and push it; the topic stays.
        Command::Subcontext { name, body } => {
            subcontext_command(name, body, caps, host, trace, outer, peers)
        }
        // A value expression against the thread's node becomes the
        // topic.
        Command::Expr(expr) => expr_command(
            expr,
            matches!(mode, PipeMode::Value),
            caps,
            host,
            trace,
            outer,
            peers,
        ),
        // ... and a pushed one is a computed column.
        Command::ExprPush { name, expr } => {
            expr_push_command(name, expr, caps, host, trace, outer, peers)
        }
        // `| .%` — the fields push: each field of the topic record
        // becomes a named regula; the topic stays the record.
        Command::FieldsPush => caps
            .into_iter()
            .map(|mut c| {
                match &c.topic {
                    Some(Value::Record(fields)) => {
                        for (k, v) in fields.clone() {
                            c.register.push(Reg {
                                prov: c.prov.part(&k),
                                site: host.origin_at(&c.ext),
                                placed: host.placed(&c.ext),
                                name: Some(k),
                                value: v,
                            });
                        }
                    }
                    // A topic that is not a record has no fields to
                    // file: refused by name, never a silent empty push.
                    other => record_refusal(format!(
                        "the fields push '| .%' takes a record topic, not {}; a plain '| .' pushes any topic as one regula",
                        match other {
                            Some(Value::Null) | None => "a node with no topic".to_string(),
                            Some(Value::Str(_)) => "text".to_string(),
                            Some(Value::Int(_) | Value::Float(_)) => "a number".to_string(),
                            Some(Value::Bool(_)) => "a boolean".to_string(),
                            Some(Value::List(_)) => "a list".to_string(),
                            Some(_) => "a value".to_string(),
                        }
                    )),
                }
                c
            })
            .collect(),
        // `.%(...)` / `.name%(...)` — build the record and push it,
        // the topic left as it was (`.%%(...)`: the enriched
        // register view, as `%%(...)` renders it).
        Command::RecordPush {
            name,
            call,
            enriched,
        } => record_push_command(name, call, enriched, caps, host, trace, outer, peers),
        // `@| .name(body)` — the aggregation pipe's push (ruling
        // 2026-11-04): the context collapses to the one thread the
        // pipe answers, standing nowhere, its topic the list it was
        // handed, the body's value pushed on it under the name.
        Command::AggPush {
            name,
            body,
            keep: false,
            ..
        } => {
            if caps.is_empty() {
                return caps;
            }
            let mut seed = seed_capsa(&caps, host);
            let scope = seed
                .scope_at(crate::pipeline::run::group_ordinal(), peers, outer)
                .of_group()
                .whole_of(&caps);
            // (the value with its tree: a record or a list pushed
            // keeps a part for each field and item)
            let (value, tree) =
                crate::pipeline::operand::operand_tree(host, &seed.ext, body, trace, scope);
            seed.ext = host.unplaced_ext();
            seed.register.push(Reg {
                prov: tree,
                site: host.origin_at(&seed.ext),
                placed: host.placed(&seed.ext),
                name: name.clone(),
                value,
            });
            vec![seed]
        }
        // `| .name@(body)` — the aggregate push: the body runs once
        // over the context as a whole, and its value is pushed under
        // the name on every thread; the context passes on unchanged.
        // `| .name@{.x}(body)` runs it per partition of the selector's
        // regulae, pushing each partition's value on its members.
        Command::AggPush {
            name,
            body,
            regs,
            window,
            ..
        } => {
            if caps.is_empty() {
                return caps;
            }
            // `| .name@{sel}[span][cond](body)` — the windowed push
            if let Some(window) = window {
                return windowed_push(name, body, regs, window, caps, host, trace, outer, peers);
            }
            if regs.is_empty() {
                let seed = seed_capsa(&caps, host);
                // the whole context is the one group
                let scope = seed
                    .scope_at(1, peers, outer)
                    .among(crate::pipeline::Count::Of(1))
                    .whole_of(&caps);
                let (value, prov) =
                    crate::pipeline::operand::operand_tree(host, &seed.ext, body, trace, scope);
                return caps
                    .into_iter()
                    .map(|mut c| {
                        c.register.push(Reg {
                            prov: prov.clone(),
                            site: host.origin_at(&c.ext),
                            placed: host.placed(&c.ext),
                            name: name.clone(),
                            value: value.clone(),
                        });
                        c
                    })
                    .collect();
            }
            let Some(groups) = partition_by(regs, &caps, host) else {
                return Vec::new();
            };
            // Each thread stands in one partition: it is handed to its
            // partition's scope and taken back where it stood. (Every
            // thread was copied for its partition, a copy of the whole
            // context for each such push.)
            let mut pool: Vec<Option<Thread<H::Ext>>> = caps.into_iter().map(Some).collect();
            let mut pushed: Vec<Option<(Value, Prov)>> = vec![None; pool.len()];
            // (the partitions' number: what their ordinal runs up to)
            let partitions = crate::pipeline::Count::Of(groups.len());
            for (k, (_, members)) in groups.into_iter().enumerate() {
                let seed_members: Vec<Thread<H::Ext>> = members
                    .iter()
                    .map(|&i| pool[i].take().expect("every thread in one partition"))
                    .collect();
                let seed = seed_capsa(&seed_members, host);
                // the context operands in the body are the
                // partition's, as the fold has them (spec: the
                // selector "feeds the body each partition"): `@@_`
                // and `@_` read its members. They were handed the
                // whole context's, so `.t@{.c}(@@_::n | sum)` pushed
                // the context's sum on every partition.
                let part = Peers::new(seed_members);
                // the partition's ordinal in the selector's order
                let scope = seed
                    .scope_at(k + 1, peers.is_some().then_some(&part), outer)
                    .among(partitions)
                    .whole_of(&part.caps);
                let (value, prov) =
                    crate::pipeline::operand::operand_tree(host, &seed.ext, body, trace, scope);
                for (i, c) in members.into_iter().zip(part.caps) {
                    pool[i] = Some(c);
                    pushed[i] = Some((value.clone(), prov.clone()));
                }
            }
            pool.into_iter()
                .enumerate()
                .map(|(i, c)| {
                    let mut c = c.expect("every thread taken back from its partition");
                    let (value, prov) = pushed[i].take().expect("every thread in one partition");
                    c.register.push(Reg {
                        prov,
                        site: host.origin_at(&c.ext),
                        placed: host.placed(&c.ext),
                        name: name.clone(),
                        value,
                    });
                    c
                })
                .collect()
        }
        // `@| %(…)` — the aggregate record: every field a body over
        // the context as a whole; one thread, the record its topic,
        // the shared regulae its register.
        //
        // The one value of the whole context stands on no node, as a
        // reducer's answer does (the user's ruling of 2026-12-23,
        // L128: "there should not be any difference between @| count
        // and @| (count), ever. The parens is a subcontext, which
        // receives the same input and returns the same output"; and
        // of the same evening: "the topic is affected in the end when
        // the subcontext returns, but the position should not be").
        // So the record here, the expression and the recall of the
        // two arms below: the seed is what the body reads against,
        // and the thread that answers has no place. Until 0.80 it
        // stood on the first node of the context, the seed's, and
        // `@| %(n = count) | ::title` answered the first node's
        // title with no word. Under a fold each partition alike; a
        // fold by a mark sets its threads on the mark's node after
        // the command ([`fold_command`]).
        Command::AggRecord { call, enriched } => {
            let seed = seed_capsa(&caps, host);
            let scope = seed
                .scope_at(crate::pipeline::run::group_ordinal(), peers, outer)
                .of_group()
                .whole_of(&caps);
            let built = match record_fields_prov(&call.args, host, &seed.ext, trace, scope) {
                Ok(f) => f,
                Err(why) => {
                    crate::pipeline::record_refusal(why);
                    let mut out = seed;
                    out.topic = Some(Value::Null);
                    out.ext = host.unplaced_ext();
                    return vec![out];
                }
            };
            let (fields, prov) = if *enriched {
                let mut fields = named_register_fields(&seed.register);
                let mut parts = named_register_parts(&seed.register);
                for (name, value, p) in built {
                    match fields.iter_mut().find(|(n, _)| n == &name) {
                        Some((_, v)) => *v = value,
                        None => fields.push((name.clone(), value)),
                    }
                    match parts.iter_mut().find(|(n, _)| n == &name) {
                        Some((_, q)) => *q = p,
                        None => parts.push((name, p)),
                    }
                }
                (fields, Prov::record(parts))
            } else {
                split_fields(built)
            };
            let mut out = seed;
            out.topic = Some(Value::Record(fields.into()));
            out.prov = prov;
            out.ext = host.unplaced_ext();
            vec![out]
        }
        // `@| @(0; $_)`, `@| 0` — an expression over the context as
        // a whole: the seed thread's topic is the list of the topics,
        // and the one thread out holds the expression's value.
        Command::AggExpr(expr) => {
            let seed = seed_capsa(&caps, host);
            let mut out = expr_command_at(
                expr,
                true,
                Some(crate::pipeline::run::group_ordinal()),
                vec![seed],
                Some(&caps),
                host,
                trace,
                outer,
                peers,
            );
            for thread in &mut out {
                thread.ext = host.unplaced_ext();
            }
            out
        }
        // `@| %.` / `@| $.name` — a register accessor after the
        // aggregation pipe reads once: the regulae every thread
        // shares, as one thread.
        Command::AggRecall(r) => {
            let mut out = seed_capsa(&caps, host);
            out.topic = Some(recall(&out.register, r));
            out.prov = recall_prov(&out.register, r);
            out.ext = host.unplaced_ext();
            vec![out]
        }
        // Selection by ordinal from the whole context, with the same
        // numbering as the navigation-side predicates.
        Command::Select(pred @ (Predicate::Index(_) | Predicate::Range(..) | Predicate::Positions(_))) => {
            positional(caps, pred)
        }
        // (A range form is resolved at the invocation, and a
        // parameter left over in one is refused where the definition
        // is read, "a range form's parameter left unresolved": the
        // arm is the match's own, and no query reaches it. The review
        // of 2026-12-17, commands-stdlib D3, ran the shapes.)
        Command::Select(Predicate::RangeForm(_, _)) => Vec::new(),
        // A computed bracket (`@| [$.pos]`, `@| [@(2; 4)]`) reads no
        // node: its value, read once against the first thread's
        // scope, is the ordinal or the ordinal list; any other
        // value filters by truthiness as a condition would.
        Command::Select(Predicate::Computed(op)) => {
            // the bracket's value whole: a range lists several
            // ordinals (`@| [1..($.n)]`), and the first of them alone
            // was read
            let picked = match caps.first() {
                Some(c) => {
                    let read = |o: &Operand| {
                        crate::pipeline::operand::operand_value(
                            host,
                            &c.ext,
                            o,
                            trace,
                            c.scope_unnumbered(peers, outer),
                        )
                    };
                    crate::pipeline::computed_pick(op, &read)
                }
                None => return caps,
            };
            // The ordinal is one value for the context, as a
            // command's operand after this pipe is: where the bracket
            // reads something of a thread, a regula, it is read on
            // every thread, and two threads that disagree refuse it
            // (spec: "read on every thread and refused where two of
            // them disagree"; "Predicates are commands too"). The
            // first thread's value was taken in silence: `/rows/* |
            // .k(::n) @| [$.k]` answered the first row, and with a
            // null default read as an ordinal, `@| [$.k ?? 0]`
            // answered nothing by the first thread's zero. Lang's
            // finding of 2026-12-21.
            if matches!(picked, Ok(Some(_)))
                && reads_a_thread(op)
                && let Some(first) = caps.first()
            {
                let scale = |e: &str| host.scale_of(e);
                // (a range is read by its bounds: one open on a side
                // is no value)
                let parts: Vec<&Operand> = match op {
                    Operand::Range { from, to, step } => [from, to, step]
                        .into_iter()
                        .flatten()
                        .map(|bound| bound.as_ref())
                        .collect(),
                    other => vec![other],
                };
                for part in parts {
                    if !reads_a_thread(part) {
                        continue;
                    }
                    let value_on = |c: &Thread<H::Ext>| {
                        crate::pipeline::operand::operand_value(
                            host,
                            &c.ext,
                            part,
                            trace,
                            c.scope_unnumbered(peers, outer),
                        )
                    };
                    let value = value_on(first);
                    let key = value.sort_key_with(&scale);
                    for (i, c) in caps.iter().enumerate().skip(1) {
                        let other = value_on(c);
                        if other.sort_key_with(&scale) != key {
                            let written = crate::syntax::unparse::operand_text(op);
                            let read = crate::syntax::unparse::operand_text(part);
                            record_refusal(format!(
                                "'@| [{written}]': '{read}' is read on each thread, and the \
                                 threads disagree: {value} on the first, {other} on thread {}. \
                                 One value for the context is pushed before the pipe, or \
                                 reduced inside the brackets",
                                i + 1
                            ));
                            return Vec::new();
                        }
                    }
                }
            }
            match picked {
                Ok(Some(pred)) => positional(caps, &pred),
                Ok(None) => apply_command(
                    &Command::Filter(PredExpr::Truthy(op.clone())),
                    caps,
                    host,
                    trace,
                    outer,
                ),
                Err(why) => {
                    record_refusal(why);
                    Vec::new()
                }
            }
        }
        // `@| [cond]` — a condition in select position is the thread
        // filter, in its canonical form (ruling 2026-11-21): each
        // thread judged on its own topic, node and capsa, the ones
        // that hold passed on, as `| [cond]` filters them.
        Command::Select(Predicate::Expr(e)) => {
            filter_command(e, caps, host, trace, outer, peers)
        }
        // Per-thread filter: each thread is kept iff the condition
        // holds against its node.
        Command::Filter(cond) => filter_command(cond, caps, host, trace, outer, peers),
        // `@|{.g} …` — the fold by a regula (spec: The Pipeline): the
        // context partitioned by the regula's value, the command run
        // per partition as it runs over the whole context, each
        // answer with the folding regula on top.
        Command::Fold { regs, command } => {
            fold_command(regs, command, mode, caps, host, trace, outer)
        }
        // Recall a register value into the topic.
        Command::Recall(r) => caps
            .into_iter()
            .map(|mut c| {
                c.prov = recall_prov(&c.register, r);
                c.topic = Some(recall(&c.register, r));
                c
            })
            .collect(),
        // `| ,name` — the session push (spec: Capsa Operations,
        // "Session memory", draft 166): it GATHERS — one thread files
        // its topic as it is (a node the record of its properties),
        // several file the list of their topics — and the threads
        // pass on untouched. (Its own rule, not the gather's: `@| @`
        // answers a list of one for one thread since the ruling of
        // 2026-11-22, and the push keeps taking the one topic.)
        Command::SessionPush(name) => {
            let Some(memory) = run_option(|o| o.session.clone()) else {
                return refuse_all::<H>(
                    caps,
                    "the session memory is not open in this run: '| ,name' pushes a value into the session memory (quai, the qua REPL, a .quai file); the capsa's push is '| .name'",
                );
            };
            let topics: Vec<Value> = caps
                .iter()
                .map(|c| match &c.topic {
                    Some(t) => t.clone(),
                    None => host.node_to_json(&c.ext),
                })
                .collect();
            let value = match topics.len() {
                1 => topics.into_iter().next().unwrap_or(Value::Null),
                _ => Value::list(topics),
            };
            let arbor = run_option(|o| o.arbor);
            // the value is filed with the tree it has (a run that
            // tracks no origins has none to file)
            if crate::thread::prov::tracking() {
                let provs: Vec<Prov> = caps
                    .iter()
                    .map(|c| crate::pipeline::context::effective_prov(host, c))
                    .collect();
                let prov = match provs.len() {
                    1 => provs.into_iter().next().unwrap_or_default(),
                    _ => Prov::list(provs),
                };
                memory.borrow_mut().file_with(
                    name,
                    value,
                    prov,
                    arbor,
                    crate::pipeline::run::run_serial(),
                );
            } else {
                memory.borrow_mut().file(name, value, arbor);
            }
            caps
        }
        // `| &$.p` — the quarq the register holds runs here on each
        // thread, its body the next commands (spec: Quarqs); late
        // bound, so the registers and the cursor are read now.
        // a parameter in command position never reaches the
        // evaluator: substitution fills it or the parser refuses
        Command::Param { name, .. } => {
            record_refusal(format!(
                "parameter '${name}' stands in command position without a quarq"
            ));
            caps
        }
        Command::Hole { hole, .. } => {
            record_refusal(format!(
                "expansion '${{{}}}' stands outside a quarq template",
                hole.text
            ));
            caps
        }
        // `| &$.x!` / `| &$.x!!` — the held quarq applied on the capsa
        // as it stood before the regula holding `x` (spec: Quarqs,
        // the held quarq's appliers): the body's recalls and marks
        // see what stood before the push, and what the body pushes
        // itself (ruling 2026-11-10); `!` keeps the applying cursor,
        // `!!` takes the topic and position recorded at the push;
        // pushes the body makes land in the applying thread.
        //
        // The body's thread CARRIES that capsa as its register, so
        // every command of the body reads it, whatever it rebuilds.
        // (It was a mark on the thread, a visible prefix, which every
        // command but an expression dropped: `q(abs | $_ * $.k)`
        // read the applying thread's `k`, `q(%.)` its whole register,
        // and a body's own push stood past the prefix, unseen.)
        Command::SpliceAs { reg: r, shot } => applier_command(r, shot, caps, host, trace, outer),
        // `| &$.x` — the held quarq spliced: its body runs as if
        // written in place (ruling 2026-11-10), on the whole context
        // where every thread holds the same quarq, so `@_`,
        // `@| count` and `,x` inside it see what they would see
        // written there. (It ran per thread always: `@| count` in a
        // body counted one.) Threads holding different quarqs, or a
        // projector, are read each on its own.
        Command::Splice(r) => splice_command(r, caps, host, trace, outer, peers),
    }
}

/// Whether `#` is written over a header computed elsewhere,
/// `#(--header=(t | header))`: its first operand an expression.
fn header_is_computed(call: &FnCall) -> bool {
    matches!(
        call.args.iter().find(|a| !matches!(a, Arg::Opt { .. })),
        Some(Arg::Expr(_))
    )
}

// `#(--header=(t | header))` — a header computed elsewhere
// (spec: The Table): read in the thread's scope, then the
// table is built under it as under a written one. After
// `@|` the stream's first thread reads it.
fn computed_header_command<H: Host>(
    call: &FnCall,
    command: &Command,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    let Some(Arg::Expr(expr)) = call.args.iter().find(|a| !matches!(a, Arg::Opt { .. })) else {
        unreachable!()
    };
    let agg = matches!(command, Command::Agg(_));
    let mut out = Vec::new();
    let mut built: Option<Command> = None;
    let n = caps.len();
    let mut stream = Vec::with_capacity(n);
    for (i, c) in caps.into_iter().enumerate() {
        if built.is_none() || !agg {
            let scope = c.scope_at(i + 1, peers, outer);
            let value = group_value(host, &c.ext, expr, trace, scope);
            let arg = match stdlib::computed_header(value) {
                Ok(arg) => arg,
                Err(e) => {
                    record_refusal(e);
                    continue;
                }
            };
            let rebuilt = FnCall {
                headless: false,
                name: "#".into(),
                args: std::iter::once(arg)
                    .chain(
                        call.args
                            .iter()
                            .filter(|a| matches!(a, Arg::Opt { .. }))
                            .cloned(),
                    )
                    .collect(),
            };
            built = Some(if agg {
                Command::Agg(rebuilt)
            } else {
                Command::Func(rebuilt)
            });
        }
        if agg {
            stream.push(c);
        } else if let Some(cmd) = &built {
            out.extend(apply_command(cmd, vec![c], host, trace, outer));
        }
    }
    if agg && let Some(cmd) = &built {
        out.extend(apply_command(cmd, stream, host, trace, outer));
    }
    out
}

/// A call of the plain pipe, by its name: one arm a name, each a
/// handler that owns the name's conditions; a name with no arm takes
/// the registry's route ([`plain_by_registry`]). (The dispatcher was
/// one match of some seventy arms, a call's among them told apart by
/// guards on its name, and the order of the arms decided which one
/// won: the review of 2026-11-23, pipeline R7. An arm on a name
/// cannot shadow another, and the compiler tells a name written
/// twice.)
fn plain_command<H: Host>(
    call: &FnCall,
    command: &Command,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    match call.name.as_str() {
        "copy" => copy_command::<H>(),
        // `| shift(n)` on a value (spec: The Table, "The index",
        // draft 166): a list's items, a record's values and an
        // indexed table's cells moved n places down (null where
        // nothing stands), the keys and the labels kept; a plain
        // table moves its rows.
        "shift" => shift_values::<H>(call, caps),
        // `v | rank`, `x | rank(v)` — the ranking command on a
        // value (spec: The Row-Aligned Commands)
        "rank" => rank_values(call, caps, host, trace, outer, peers),
        "markdown" | "html" | "atrep" | "conllu" => rendered_command(call, caps, host),
        "json" | "jsonl" => json_command(caps, host),
        "link" => link_command(caps, host),
        "kaiv" => kaiv_command(caps, host),
        "xml" => xml_command(caps, host),
        "#" => hash_command(call, command, caps, host, trace, outer, peers),
        "%" | "columns" | "@" | "rows" | "fields" => {
            reading_command(call, caps, host, trace, outer, peers)
        }
        // `| tree[(…)]` — each thread's node drawn as its own tree,
        // the drawing its topic (ruling 2026-11-11; spec: The tree).
        "tree" => tree_thread_command(call, caps, host, trace, outer, peers),
        "exchange" => exchange_command(call, caps, host, trace, outer, peers),
        "graft" => graft_command(call, caps, host, trace, outer, peers),
        // `default(fallback)`: the topic when non-null, else the
        // fallback — which may be an expression evaluated against
        // the thread's own node, making `(a) | default$$.b` the
        // coalesce idiom (chainable). Literal fallbacks keep working
        // through stdlib for host-free callers.
        "default" => default_command(call, caps, host, trace, outer, peers),
        // `session(--pretty=… --precision=n)` sets the session's
        // settings and answers nothing (the threads pass, a trailing
        // call dropped by the dispatcher); `session` alone answers
        // the settings record (spec: Session settings, draft 166)
        "session" => session_command::<H>(call, caps),
        // `map(command; --to=…)` (spec: The Table, "Mapping over the
        // cells"): the command applied to every value one level deep.
        "map" => map_cells_command(call, caps, host, trace, outer, peers),
        "unit" | "convert" | "magnitude" => part_command(call, caps, host, trace, outer, peers),
        "[]" => bracket_command(call, command, caps, host, trace, outer, peers),
        "record" | "rec" => record_command(call, caps, host, trace, outer, peers),
        "ngrams" => ngrams_command(call, caps, host, trace, outer, peers),
        "pretty" => plain_by_registry(call, subtrees_for(caps, host), host, trace, outer, peers),
        _ => plain_by_registry(call, caps, host, trace, outer, peers),
    }
}

/// The threads with a node's subtree for the topic of each that
/// stands on a node with nothing projected: what `| pretty` draws
/// there, "the value `| json` writes" (spec: Output Commands; the
/// user's ruling of 2026-12-21, L6 (a): the node's subtree after
/// either pipe). It drew null, with no word.
fn subtrees_for<H: Host>(caps: Vec<Thread<H::Ext>>, host: &H) -> Vec<Thread<H::Ext>> {
    caps.into_iter()
        .map(|mut c| {
            if c.topic.is_none() && host.node_ref(&c.ext).is_some() {
                c.prov = effective_prov(host, &c);
                c.topic = Some(host.node_to_json(&c.ext));
            }
            c
        })
        .collect()
}

/// The registry's routes for a call of the plain pipe: a keyed
/// command and an association over the thread's members or its
/// table, a reducer read as a command of one value, and the plain
/// scalar, which may expand one topic into several (`lines`) and
/// fork the thread. In this order, as the one match had them.
fn plain_by_registry<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    let name = call.name.as_str();
    // (only the three quantity words name a part by `--to`, and they
    // have their arm: [`part_command`])
    debug_assert!(!crate::syntax::parser::names_a_part(name) || !names_its_part(call));
    if stdlib::known_keyed(name) {
        keyed_over_members(call, caps, host, trace, outer, peers)
    } else if stdlib::association(name) {
        association_over_members(call, caps, host, trace, outer, peers)
    } else if stdlib::known_agg(name)
        // A reducing command on the plain pipe reduces each thread's
        // list topic (a group's members): per-thread work, the
        // plain pipe's. A non-list topic reduces as a singleton. The
        // reduction consumes the members: they no longer correspond
        // to the topic. (`| [$.pos]` reads its expression per
        // thread, and the two renderers a value: the scalar route.
        // The retired `table` stood in this list and in two more: its
        // name is refused before any of them is asked, by the row
        // that retires it. The review of 2026-12-17, commands-stdlib
        // D2.)
        && !matches!(name, "ngrams" | "csv" | "pretty" | "[]")
    {
        agg_as_func_command(call, caps, host, trace, outer, peers)
    } else {
        func_command(call, caps, host, trace, outer, peers)
    }
}

/// `| copy` where the host does not copy: the output boundary is the
/// tool's (spec: The clipboard). `qua`, the notebook and the browser
/// hosts take the command off the end and copy what they would have
/// printed; reaching the executor means the host does not copy, or
/// the command stood inside a subcontext's body.
fn copy_command<H: Host>() -> Vec<Thread<H::Ext>> {
    record_refusal(
        "copy stands last and is the tool's: the host that prints the output applies it; this host does not copy, or the command stood inside a subcontext's body"
            .into(),
    );
    Vec::new()
}

/// `| kaiv` mirrors `| json`: a topic value renders as a one-value
/// kaiv document; a node context renders its subtree's value form.
/// `@| kaiv` (stdlib) renders the whole stream as one document.
#[cfg(not(feature = "kaiv"))]
fn kaiv_command<H: Host>(caps: Vec<Thread<H::Ext>>, _host: &H) -> Vec<Thread<H::Ext>> {
    record_refusal("kaiv output is not compiled in (feature kaiv)".into());
    caps
}

/// `| kaiv` mirrors `| json`: a topic value renders as a one-value
/// kaiv document; a node context renders its subtree's value form.
/// `@| kaiv` (stdlib) renders the whole stream as one document.
#[cfg(feature = "kaiv")]
fn kaiv_command<H: Host>(caps: Vec<Thread<H::Ext>>, host: &H) -> Vec<Thread<H::Ext>> {
    caps.into_iter()
        .map(|mut c| {
            let doc = match &c.topic {
                Some(t) => crate::pipeline::kaiv_out::document(std::slice::from_ref(t)),
                None => crate::pipeline::kaiv_out::document(std::slice::from_ref(
                    &host.node_to_json(&c.ext),
                )),
            };
            c.prov = effective_prov(host, &c);
            c.topic = Some(Value::Str(doc.unwrap_or_else(|e| e)));
            c
        })
        .collect()
}

/// `| #`: over a header computed elsewhere, the table built under it
/// ([`computed_header_command`]); else the reading of a node or of a
/// value ([`reading_command`]).
fn hash_command<H: Host>(
    call: &FnCall,
    command: &Command,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    if header_is_computed(call) {
        return computed_header_command(call, command, caps, host, trace, outer, peers);
    }
    reading_command(call, caps, host, trace, outer, peers)
}

/// `| %` under either of its names: `columns` is "the name of `| %`"
/// (the commands' table), as `rows` is of `| @`. (The node's reading
/// asked for the sign alone: `/rows/1 | columns` was refused as rows
/// with no field names and `/rows/1 | rows` answered `@(null)`, where
/// the signs answer the record and the pointed refusal. The review of
/// 2026-12-17, commands-stdlib W3.)
fn reads_columns(name: &str) -> bool {
    matches!(name, "%" | "columns")
}

/// `| #`, `| %`, `| @`, `| fields`. On a node: `| #` a `tabula` node
/// read as a table (spec: The Table); `| %` the record of its
/// properties (draft 164); `| @` has no reading of a node and is
/// refused with the pointer. On a value, the readings of the value,
/// by the registry's route. (Where any thread stands on a node the
/// whole context takes the node's reading: the test asks every
/// thread, and stays as it was.)
fn reading_command<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    let on_a_node = caps.iter().any(|c| c.topic.is_none())
        || (reads_columns(&call.name)
            && caps.iter().any(|c| match &c.topic {
                Some(Value::Node(_)) => true,
                Some(Value::List(items)) => items.iter().any(|v| matches!(v, Value::Node(_))),
                _ => false,
            }));
    if on_a_node {
        node_readings(call, caps, host, trace, outer, peers)
    } else {
        plain_by_registry(call, caps, host, trace, outer, peers)
    }
}

/// Whether the call names the part of a structure it applies to,
/// `--to=target`.
fn names_its_part(call: &FnCall) -> bool {
    call.args
        .iter()
        .any(|a| matches!(a, Arg::Opt { name, .. } if name == "--to"))
}

/// `unit(U; --to=target)`, and `convert` and `magnitude` the same
/// (rulings 2026-11-24: "--to agreed", "yes, convert and magnitude
/// take --to as well"): the command applied to one part of a
/// structure, named as `map` names it. It is `map(unit(U);
/// --to=target)`. Without `--to` the three are scalars, by the
/// registry's route.
fn part_command<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    debug_assert!(crate::syntax::parser::names_a_part(&call.name));
    if !names_its_part(call) {
        return plain_by_registry(call, caps, host, trace, outer, peers);
    }
    // a part the structure has not is refused (ruling 2026-11-24:
    // "--to should refuse a column or field that is missing"): the
    // three do not make a column as `map` does, and a unit applied
    // to nothing was a column of nulls
    if let Some(why) = caps
        .iter()
        .find_map(|c| part_lacking(call, c.topic.as_ref()))
    {
        return refuse_all::<H>(caps, &why);
    }
    map_cells_command(&targeted_as_map(call), caps, host, trace, outer, peers)
}

/// `| [...]`, the bracket after the plain pipe.
///
/// `| [n]` built by a template or a constructor (`q(… | [${$_}])`
/// filled with an ordinal): the written form is refused when the
/// query is parsed, and the built one here, in the same words.
///
/// `| [$.pos]`, brackets that look at no node, read per thread: any
/// value but an ordinal is the condition it always was, judged by
/// truthiness. An integer or a list of integers selected the rows or
/// items of the topic until 0.73: retired with the written `| [n]`
/// (ruling 2026-11-21: "Piping into a predicate filters threads"),
/// and refused here, where the value is first known, with the
/// spelling without the pipe.
fn bracket_command<H: Host>(
    call: &FnCall,
    command: &Command,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    if !call.args.iter().any(|a| matches!(a, Arg::Expr(_))) {
        let written = crate::syntax::unparse::command(command);
        let bracket = written.strip_prefix("| ").unwrap_or(&written);
        record_refusal(format!(
            "'| {bracket}' is retired: after a pipe a bracket is a condition on the thread. \
             Inside the value it is written without the pipe, '$_{bracket}'; the threads \
             are selected with '@| {bracket}'"
        ));
        return Vec::new();
    }
    let Some(Arg::Expr(op)) = call.args.first() else {
        unreachable!("checked above")
    };
    caps.into_iter()
        .enumerate()
        .flat_map(|(i, c)| {
            let read = |o: &Operand| {
                crate::pipeline::operand::operand_value(
                    host,
                    &c.ext,
                    o,
                    trace,
                    c.scope_at(i + 1, peers, outer),
                )
            };
            match crate::pipeline::computed_pick(op, &read) {
                Err(why) => {
                    record_refusal(why);
                    Vec::new()
                }
                Ok(Some(_)) => {
                    let written = crate::syntax::unparse::operand_text(op);
                    // (a range is told as written; any other
                    // expression with the value it holds)
                    let held = match op {
                        Operand::Range { .. } => String::new(),
                        _ => format!(" ({})", read(op)),
                    };
                    // (a null default binds looser than a comparison:
                    // the test is written of it in parentheses. Since
                    // IM50 such a content is an ordinal here, and the
                    // test would have read `$.k ?? (1 != null)`.)
                    let tested = match op {
                        Operand::Coalesce { .. } => format!("({written})"),
                        _ => written.clone(),
                    };
                    record_refusal(format!(
                        "'| [{written}]' holds an ordinal here{held}, and after a \
                         pipe a bracket is a condition on the thread: inside the value \
                         it is written without the pipe, '$_[{written}]'; the threads \
                         are selected with '@| [{written}]'; a test that it is there \
                         is '@| [{tested} != null]'"
                    ));
                    Vec::new()
                }
                Ok(None) => {
                    // the condition it is, told as every
                    // other condition after the plain pipe is
                    // (the review of 2026-11-26, A32: the
                    // sweep to `@| [cond]` goes by the info,
                    // and a lone read raised none)
                    let cond = PredExpr::Truthy(op.clone());
                    accepted_spelling(&Command::Filter(cond.clone()));
                    // (the thread keeps its number in the context)
                    crate::pipeline::run::hand_ordinal_base(base_beside(i, peers));
                    let _own = crate::pipeline::run::own_numbers();
                    filter_command(&cond, vec![c], host, trace, outer, peers)
                }
            }
        })
        .collect()
}

/// `| ngrams(n)` on a list reads its items, as `| bigrams` does (it
/// read the list as its text, "a, b, c,"); on a text it is the
/// windows of the text's words, thread by thread. (`ngrams` is both:
/// `@| ngrams(n)` windows the stream, `| ngrams(n)` the word n-grams
/// of a text.) Where any thread holds a list each thread takes its
/// own road: the test asks every thread, and stays as it was.
fn ngrams_command<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    if !caps.iter().any(|c| matches!(c.topic, Some(Value::List(_)))) {
        return plain_by_registry(call, caps, host, trace, outer, peers);
    }
    caps.into_iter()
        .enumerate()
        .flat_map(|(at, c)| {
            // (the thread keeps its number in the context)
            crate::pipeline::run::hand_ordinal_base(base_beside(at, peers));
            let _own = crate::pipeline::run::own_numbers();
            if matches!(c.topic, Some(Value::List(_))) {
                agg_as_func_command(call, vec![c], host, trace, outer, peers)
            } else {
                func_command(call, vec![c], host, trace, outer, peers)
            }
        })
        .collect()
}

/// A call of the aggregation pipe, by its name: one arm a name, each
/// a handler that owns the name's conditions; a name with no arm
/// takes the registry's route ([`aggregating_by_registry`]).
fn aggregating_command<H: Host>(
    call: &FnCall,
    command: &Command,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    match call.name.as_str() {
        "#" => table_of_the_context(call, command, caps, host, trace, outer, peers),
        // `@| zscore([sample][, key])` — each thread's topic becomes
        // its standard score over the context, or over its
        // partition. Row-aligned like `shift`.
        "zscore" => {
            // a thread standing on a node with nothing projected has
            // no value to score and answers null: the run says so, as
            // it does under `sum` and `cc` (NOT_A_VALUE; `/* @|
            // zscore` answered null on every thread with no word,
            // lang's replay of 2026-12-04)
            tell_unprojected(call, &caps, host, crate::value::ambient::Unread::Null);
            zscore_command(call, caps, host, trace, outer, peers)
        }
        // `@| rank` — each thread's topic becomes its rank over the
        // context's topics. Row-aligned like `zscore`, and told as
        // it is over nodes with nothing projected (`/books/* @| rank`
        // answered a null a thread with no word; the review of
        // 2026-12-17, fix F29).
        "rank" => {
            tell_unprojected(call, &caps, host, crate::value::ambient::Unread::Null);
            crate::pipeline::context::rank_command(call, caps, host)
        }
        // `@| outline[(level; text; --style="1.")]` — each thread's
        // topic becomes its line of the outline, numbered under
        // `--style`. Row-aligned like `shift`.
        "outline" => outline_command(call, caps, host, trace, outer, peers),
        // `@| tree[(…)]` — the context drawn as a tree, one text
        // value (spec: The tree).
        "tree" => tree_command(call, caps, host, trace, outer, peers),
        // `@| threads` — the thread tree (spec: The Pipeline, the
        // thread tree): the lineage the run recorded, as one text.
        "threads" => threads_command(call, caps, host),
        // `@| collapse` — one thread per distinct node among the
        // context's threads (spec: Expansion paths), the merge the
        // navigation no longer makes.
        "collapse" => collapse_command(call, caps, host),
        // `@| edges(->road)` / `@| nodes` — the context's graph as a
        // table (spec: The graph as a table).
        "edges" | "nodes" => graph_table_command(call, caps, host, trace),
        // `@| timeline(EXPR[; ANCHOR][; forward])` — the narrative
        // point carried from thread to thread. Row-aligned like
        // `shift`.
        "timeline" => {
            // (with no expression written the topic is the time
            // expression, and a node with nothing projected has
            // none: a record of nulls a thread, told as `zscore` is)
            if !call.args.iter().any(|a| !matches!(a, Arg::Opt { .. })) {
                tell_unprojected(call, &caps, host, crate::value::ambient::Unread::ReadNull);
            }
            timeline_command(call, caps, host, trace, outer, peers)
        }
        // The order/selection family is thread-preserving: it
        // reorders or picks, never reduces, so nodes and registers
        // ride along (making `@| sort_by(…) @| reverse | [..n]`
        // compose). The effective topic is baked in, keeping value
        // outputs identical to a plain reduction's.
        // (`sample` and `shuffle` pick and reorder likewise: the
        // threads drawn are the threads, nodes and registers with
        // them, so `/row @| sample(5) | ::Name` reads the five rows;
        // they answered the threads' values, null for a node)
        "sort" | "unique" | "reverse" | "first" | "last" | "sample" | "shuffle" => {
            order_command(call, caps, host)
        }
        _ => aggregating_by_registry(call, caps, host, trace, outer, peers),
    }
}

/// The registry's routes for a call of the aggregation pipe: an
/// association (`@| corr(:a; :b)` and its kin reduce two per-thread
/// expressions to one number over the whole context), a keyed
/// command (it reorders or filters the threads themselves, nodes,
/// registers and topics kept), and the reduction of the context's
/// topics to a new context.
fn aggregating_by_registry<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    let name = call.name.as_str();
    if stdlib::association(name) {
        association_command(call, caps, host, trace, outer, peers)
    } else if stdlib::known_keyed(name) {
        keyed_agg(call, caps, host, trace, outer, peers)
    } else {
        agg_command(call, caps, host)
    }
}

/// `@| #`: over a header computed elsewhere, the table built under it
/// ([`computed_header_command`]). `@| #(-c=$.cols)`, `@| #(-i=$.levels)`:
/// an option holding an expression reads it once, against the first
/// thread's scope (ruling 2026-11-06: a list held by any expression
/// reads as the several values). Else the context's table.
fn table_of_the_context<H: Host>(
    call: &FnCall,
    command: &Command,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    if header_is_computed(call) {
        return computed_header_command(call, command, caps, host, trace, outer, peers);
    }
    let holds_an_expression = call
        .args
        .iter()
        .any(|a| matches!(a, Arg::Opt { value: Some(v), .. } if !matches!(v, Operand::Lit(_))));
    if !holds_an_expression {
        return agg_command(call, caps, host);
    }
    let resolved = match caps.first() {
        Some(c) => resolve_options(call, host, &c.ext, trace, c.scope_unnumbered(peers, outer)),
        None => call.clone(),
    };
    agg_command(&resolved, caps, host)
}

/// `| markdown`, `| html`, `| atrep`, `| conllu`: a node context renders
/// its subtree through the koine renderer (sections, paragraphs, quotes,
/// lists, verbatim: whatever vocabulary the host speaks); a topic value
/// renders as text. The export button and the pipe are the same verb.
fn rendered_command<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
) -> Vec<Thread<H::Ext>> {
    caps.into_iter()
        .map(|mut c| {
            let v = match &c.topic {
                Some(t) => Value::Str(host.render_values(std::slice::from_ref(t), &call.name)),
                None => Value::Str(host.render_node(&c.ext, &call.name)),
            };
            c.prov = effective_prov(host, &c);
            c.topic = Some(v);
            c
        })
        .collect()
}

/// `| json` in a node context (no topic yet) serializes the node's
/// subtree back to JSON, the encode half of the node-mode pair
/// (`decode(json)` is the parse half); with a topic it is the value's
/// serializer.
fn json_command<H: Host>(caps: Vec<Thread<H::Ext>>, host: &H) -> Vec<Thread<H::Ext>> {
    caps.into_iter()
        .map(|mut c| {
            let v = match &c.topic {
                Some(t) => Value::Str(t.to_json()),
                None => Value::Str(host.node_to_json_text(&c.ext)),
            };
            c.prov = effective_prov(host, &c);
            c.topic = Some(v);
            c
        })
        .collect()
}

/// `| link`: the thread's node as a clickable result, the host's
/// `::link` record (title, href, text), whatever the topic was, so
/// `::lemma | link` still links the section. A host with no notion of a
/// link yields null.
fn link_command<H: Host>(caps: Vec<Thread<H::Ext>>, host: &H) -> Vec<Thread<H::Ext>> {
    caps.into_iter()
        .map(|mut c| {
            c.topic = Some(host.property_of(&c.ext, "link").unwrap_or(Value::Null));
            c.prov = host.prov_at(&c.ext);
            c
        })
        .collect()
}

/// `| xml` mirrors `| json`: a topic value serializes to XML (record
/// fields are elements, `@name` fields attributes, the field under the
/// empty name the text; a list repeats an `<item>`); a node context
/// serializes the subtree.
fn xml_command<H: Host>(caps: Vec<Thread<H::Ext>>, host: &H) -> Vec<Thread<H::Ext>> {
    caps.into_iter()
        .map(|mut c| {
            let xml = match &c.topic {
                Some(t) => host.value_to_xml(t, "item"),
                None => host.node_to_xml(&c.ext),
            };
            c.prov = effective_prov(host, &c);
            c.topic = Some(Value::Str(xml));
            c
        })
        .collect()
}

/// `record(...)` (alias `rec`) builds a record per thread: expression
/// fields evaluate against the thread's node, auto-named by their
/// projection or named by a preceding literal.
fn record_command<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    caps.into_iter()
        .enumerate()
        .map(|(i, mut c)| {
            let scope = c.scope_at(i + 1, peers, outer);
            match crate::pipeline::operand::record_build(&call.args, host, &c.ext, trace, scope) {
                Ok((record, provs)) => {
                    let (_, prov) = split_fields(
                        record
                            .iter()
                            .cloned()
                            .zip(provs)
                            .map(|((k, v), p)| (k, v, p))
                            .collect(),
                    );
                    c.topic = Some(Value::Record(record));
                    c.prov = prov;
                }
                Err(why) => {
                    crate::pipeline::record_refusal(why);
                    c.topic = Some(Value::Null);
                }
            }
            c
        })
        .collect()
}

/// A keyed command on the plain pipe works on each thread's members (a
/// group's rows): reorder or filter them, rebuild the list topic from
/// the survivors. A memberless thread ranks the rows of its table topic
/// or the items of its list topic, the table (the list) answered, the
/// index kept (ruling 2026-11-05: `| mean(--by=:Sex) |
/// sort_by(:::index)`); any other memberless thread is refused with the
/// pointer.
fn keyed_over_members<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    if caps.iter().any(|c| {
        !c.has_members(outer) && !matches!(c.topic, Some(Value::Table(_) | Value::List(_)))
    }) {
        return refuse_all::<H>(
            caps,
            &format!(
                "'{n}' ranks a context: write '@| {n}(…)'; on the plain pipe it ranks the \
                 rows of a table or the items of a list",
                n = call.name
            ),
        );
    }
    caps.into_iter()
        .map(|mut c| {
            if !c.has_members(outer) {
                return keyed_over_value(call, c, host, trace, outer, peers);
            }
            let members = keyed_agg(call, c.take_members(outer), host, trace, outer, peers);
            c.topic = Some(Value::list(
                members
                    .iter()
                    .map(|m| crate::pipeline::effective_topic(m, host))
                    .collect(),
            ));
            c.prov = Prov::list(members.iter().map(|m| effective_prov(host, m)).collect());
            c.members = crate::thread::Members::own(members);
            c
        })
        .collect()
}

/// An association on the plain pipe reads its two expressions off each
/// thread's members (a list topic of records), `| :rows | corr(:x; :y)`.
/// A memberless thread with a table (or a list of records) as its topic
/// reads the pairs off its rows, each a record (finding 2026-11-05:
/// `$,t | corr(:a; :b)` answered null where the mount form answered);
/// one with no rows to pair reads its own two reads.
fn association_over_members<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    caps.into_iter()
        .map(|mut c| {
            let mut members = c.take_members(outer);
            if members.is_empty() {
                let rows: Vec<Value> = match &c.topic {
                    Some(Value::Table(t)) => {
                        let names: Vec<String> = (0..t.width()).map(|j| t.column_name(j)).collect();
                        t.rows()
                            .map(|r| Value::record(names.iter().cloned().zip(r.iter()).collect()))
                            .collect()
                    }
                    Some(Value::List(items))
                        if items.iter().all(|i| matches!(i, Value::Record(_))) =>
                    {
                        items.to_vec()
                    }
                    _ => Vec::new(),
                };
                members = rows
                    .into_iter()
                    .map(|v| c.with_topic(Some(v), c.prov.clone()))
                    .collect();
            }
            c.topic = Some(if !members.is_empty() {
                associate_caps(call, &members, host, trace, outer, peers)
            } else if stdlib::agreement(&call.name) {
                Value::Null
            } else {
                // no rows to pair: the thread's own two reads, told
                // where they are lists (a node or a record holding
                // two lists answered null without a word)
                crate::pipeline::context::associate_one(call, &c, host, trace, outer, peers)
            });
            c.prov = c.prov.flat();
            c
        })
        .collect()
}

/// `| shift(n)` on a value: the items of a list, the values of a
/// record, the rows of a table (the columns of an indexed one) moved
/// by `n` places, null where nothing moves in. `apply_command`'s arm.
/// `v | rank`, `x | rank(v)` — the ranking command on the plain pipe
/// (spec: The Row-Aligned Commands): a list topic answers the list
/// of its ranks, each value ranked among the list's own; with a list
/// as its operand the topic is ranked in that list, a list topic
/// item by item, a value the list does not hold answering the rank
/// it would have there. A null topic answers null. A topic that is
/// no list, with no operand, has no list to be ranked in and is
/// refused, naming the three forms.
fn rank_values<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    use crate::syntax::ast::Operand;
    let desc = stdlib::desc_flag(call);
    let average = stdlib::average_flag(call);
    let operand: Option<Operand> = call.args.iter().find_map(|a| match a {
        Arg::Expr(e) => Some(e.clone()),
        Arg::Lit(v) => Some(Operand::Lit(v.clone())),
        _ => None,
    });
    let scale = |e: &str| host.scale_of(e);
    caps.into_iter()
        .enumerate()
        .map(|(i, mut c)| {
            // the list the topic is ranked in, read on this thread
            let among: Option<Value> = operand.as_ref().map(|e| {
                let scope = c.scope_at(i + 1, peers, outer);
                crate::pipeline::operand::operand_value(host, &c.ext, e, trace, scope)
            });
            if let Some(other) = &among
                && !matches!(other, Value::List(_))
            {
                record_refusal(format!(
                    "rank's operand is the list the topic is ranked in, and it is {}: \
                     'x | rank(v)'",
                    stdlib::kind_of(other)
                ));
                c.topic = Some(Value::Null);
                return c;
            }
            let topic = c.topic.take().unwrap_or(Value::Null);
            c.topic = Some(match (topic, among) {
                (Value::Null, _) => Value::Null,
                (Value::List(items), None) => {
                    Value::list(stdlib::ranks(&items, &items, desc, average, &scale))
                }
                (Value::List(items), Some(Value::List(among))) => {
                    Value::list(stdlib::ranks(&items, &among, desc, average, &scale))
                }
                (one, Some(Value::List(among))) => {
                    stdlib::ranks(&[one], &among, desc, average, &scale)
                        .pop()
                        .unwrap_or(Value::Null)
                }
                (other, _) => {
                    record_refusal(format!(
                        "rank ranks the values of a list ('v | rank'), the topics of the \
                         context ('@| rank') or the topic in a list ('x | rank(v)'), and the \
                         topic is {} with no list to be ranked in",
                        stdlib::kind_of(&other)
                    ));
                    Value::Null
                }
            });
            c.prov = c.prov.flat();
            c
        })
        .collect()
}

fn shift_values<H: Host>(call: &FnCall, caps: Vec<Thread<H::Ext>>) -> Vec<Thread<H::Ext>> {
    let n: i64 = match call.args.first() {
        Some(Arg::Lit(Value::Int(n))) => *n,
        None => 1,
        _ => {
            return refuse_all::<H>(
                caps,
                "shift takes the number of places, an integer: shift(2)",
            );
        }
    };
    let shifted = |items: Vec<Value>| -> Vec<Value> {
        let len = items.len() as i64;
        (0..len)
            .map(|i| {
                // saturating, as the context's shift is: the
                // least integer as the count overflowed here
                // (a panic in a debug build)
                let src = i.saturating_sub(n);
                if src < 0 || src >= len {
                    Value::Null
                } else {
                    items[src as usize].clone()
                }
            })
            .collect()
    };
    caps.into_iter()
        .map(|mut c| {
            let Some(topic) = c.topic.take() else {
                record_refusal("shift moves the values of a list, a record or a table; a node has none (a thread's neighbour is read by the windowed push, '| .name@[-1]($_)')".into());
                c.topic = Some(Value::Null);
                return c;
            };
            c.topic = Some(match topic {
                Value::List(items) => Value::list(shifted(items.to_vec())),
                Value::Record(r) => {
                    let values: Vec<Value> = r.iter().map(|(_, v)| v.clone()).collect();
                    Value::Record(r.with_values(shifted(values)))
                }
                Value::Table(t) if t.index > 0 => {
                    let w = t.width();
                    let mut columns: Vec<Vec<Value>> = (0..w)
                        .map(|j| t.rows().map(|r| r.get(j)).collect())
                        .collect();
                    for col in columns.iter_mut().skip(t.index) {
                        *col = shifted(std::mem::take(col));
                    }
                    let rows: Vec<Vec<Value>> = (0..t.n_rows())
                        .map(|i| columns.iter().map(|c| c[i].clone()).collect())
                        .collect();
                    Value::table(t.with_rows(rows))
                }
                Value::Table(t) => {
                    let w = t.width();
                    let rows: Vec<Value> = t.rows().map(|r| Value::list(r.cells())).collect();
                    let rows: Vec<Vec<Value>> = shifted(rows)
                        .into_iter()
                        .map(|r| r.into_items().unwrap_or_else(|| vec![Value::Null; w]))
                        .collect();
                    Value::table(t.with_rows(rows))
                }
                other => {
                    record_refusal(format!(
                        "shift moves the values of a list, a record or a table, not {}",
                        stdlib::kind_of(&other)
                    ));
                    Value::Null
                }
            });
            c.prov = c.prov.flat();
            c
        })
        .collect()
}

/// `session(…)`: a session's settings read or set (spec: Session
/// settings). `apply_command`'s arm.
fn session_command<H: Host>(call: &FnCall, caps: Vec<Thread<H::Ext>>) -> Vec<Thread<H::Ext>> {
    let Some(memory) = run_option(|o| o.session.clone()) else {
        return refuse_all::<H>(
            caps,
            "the session is not open in this run: 'session(…)' sets a session's settings (quai, the qua REPL, a .quai file, a one-shot qua run)",
        );
    };
    let settings = session_settings(call);
    if settings.is_empty() {
        let record = memory.borrow().settings();
        return caps
            .into_iter()
            .map(|mut c| {
                c.topic = Some(record.clone());
                // (the settings are read from no node: a value
                // computed from nothing that was read has no origin
                // (spec: Provenance of a Value). The record kept the
                // thread's, so under the layer it answered the root;
                // lang's finding of 2026-12-07)
                c.prov = crate::thread::prov::Prov::default();
                c.members = crate::thread::Members::None;
                c
            })
            .collect();
    }
    for (name, value) in settings {
        match (name.as_str(), value) {
            ("--pretty", Value::Str(w)) => match crate::pipeline::PrettyMode::parse(&w) {
                Some(m) => memory.borrow_mut().pretty = m,
                None => {
                    return refuse_all::<H>(
                        caps,
                        &format!(
                            "session: --pretty takes 'always', 'structures' or 'off', not '{w}'"
                        ),
                    );
                }
            },
            ("--precision" | "-p", Value::Int(n)) if n >= 0 => {
                memory.borrow_mut().precision = n as usize
            }
            ("--diagnostics" | "-d", Value::Str(w)) => {
                match w.parse::<crate::diagnostic::Severity>() {
                    Ok(level) => memory.borrow_mut().diagnostics = level,
                    Err(_) => {
                        return refuse_all::<H>(
                            caps,
                            &format!(
                                "session: --diagnostics takes 'error', 'warning', 'info' or 'debug', not '{w}'"
                            ),
                        );
                    }
                }
            }
            // the seed of the session's random values (spec:
            // Random Values): the runs after it draw from it
            ("--seed", Value::Int(n)) if n >= 0 => memory.borrow_mut().seed = Some(n as u64),
            // The provenance layer with every result that follows
            // (spec: The Provenance Layer): the host shows it, and
            // reads the setting before a run starts.
            ("--prov", Value::Null) => memory.borrow_mut().prov = true,
            ("--prov", Value::Str(w)) if w == "off" => memory.borrow_mut().prov = false,
            ("--prov", v) => {
                return refuse_all::<H>(
                    caps,
                    &format!(
                        "session: --prov asks for the provenance layer and '--prov=off' stops asking; it takes nothing else (given {})",
                        v.display_form()
                    ),
                );
            }
            // A digest with every result that follows, each of the
            // three by a setting of its own (spec: The Provenance
            // Layer): the host reads them before a run starts.
            ("--node-digest" | "--ancestry-digest" | "--subtree-digest", v) => {
                let on = match &v {
                    Value::Null => true,
                    Value::Str(w) if w == "off" => false,
                    v => {
                        return refuse_all::<H>(
                            caps,
                            &format!(
                                "session: {name} asks for that digest with every result and                                  '{name}=off' stops asking; it takes nothing else (not {})",
                                v.display_form()
                            ),
                        );
                    }
                };
                if let Some(setting) = memory.borrow_mut().digests.named(&name) {
                    *setting = on;
                }
            }
            // The bound of the origins a value keeps by name (spec:
            // Provenance of a Value): from this command on in the
            // run that sets it, and for the runs after it.
            ("--origins", Value::Int(n)) if n > 0 => {
                memory.borrow_mut().origins = Some(n as usize);
                crate::thread::prov::set_origin_bound(Some(n as usize));
            }
            ("--origins", Value::Str(w)) if w == "all" => {
                memory.borrow_mut().origins = Some(usize::MAX);
                crate::thread::prov::set_origin_bound(Some(usize::MAX));
            }
            ("--origins", v) => {
                return refuse_all::<H>(
                    caps,
                    &format!(
                        "session: --origins takes a number from one up, or 'all', not {}",
                        v.display_form()
                    ),
                );
            }
            // The instants that vary with the machine and the run
            // held back, as under the tool's `--reproducible` (spec:
            // Session settings; ruling AS118).
            ("--reproducible", Value::Null) => memory.borrow_mut().reproducible = true,
            ("--reproducible", Value::Str(w)) if w == "off" => {
                memory.borrow_mut().reproducible = false
            }
            ("--reproducible", v) => {
                return refuse_all::<H>(
                    caps,
                    &format!(
                        "session: --reproducible holds back the instants that vary with the machine and the run, and '--reproducible=off' stops; it takes nothing else (given {})",
                        v.display_form()
                    ),
                );
            }
            (n, v) => {
                return refuse_all::<H>(
                    caps,
                    &format!(
                        "session: '{n}' is no setting{}; the settings are '--pretty=always|structures|off', '--precision=n', '--diagnostics=error|warning|info|debug', '--prov', '--prov=off', '--origins=n|all', '--reproducible', '--reproducible=off' and '--seed=n'",
                        if matches!(v, Value::Null) {
                            String::new()
                        } else {
                            format!(" (given {})", crate::stdlib::kind_of(&v))
                        }
                    ),
                );
            }
        }
    }
    caps
}

/// `| #`, `| %`, `| @`, `| fields` where a thread stands on a node
/// (or `%` meets a node among its values): a `tabula` node read as a
/// table, the record of a node's properties, the refusal of `@` on a
/// node; on a value, the value's own reading. `apply_command`'s arm.
fn node_readings<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    // the record of a node's properties: its names, each read
    // as `::name` reads it
    let record_of = |ext: &H::Ext| {
        Value::Record(
            host.property_names_of(ext)
                .into_iter()
                .map(|n| {
                    let v = host.property_of(ext, &n).unwrap_or(Value::Null);
                    (n, v)
                })
                .collect(),
        )
    };
    caps.into_iter()
        .enumerate()
        .flat_map(|(at, mut c)| {
            // Decided per thread: a thread that holds a plain
            // value takes the plain pipe's own route, the one it
            // takes where no thread of the context stands on a
            // node. (The guard above asks whether ANY thread
            // does, and every thread then took this arm: a
            // number under `| %` passed untouched, by what a
            // sibling thread held, where it is refused.) The
            // thread keeps its number in the context.
            let on_a_node = match &c.topic {
                None => true,
                Some(Value::Node(_)) => reads_columns(&call.name),
                Some(Value::List(items)) => {
                    reads_columns(&call.name) && items.iter().any(|v| matches!(v, Value::Node(_)))
                }
                _ => false,
            };
            if !on_a_node {
                crate::pipeline::run::hand_ordinal_base(base_beside(at, peers));
                let _own = crate::pipeline::run::own_numbers();
                return agg_as_func_command(call, vec![c], host, trace, outer, peers);
            }
            // The nodes read whole here, each where it stands: the
            // thread's own, or the ones a value holds. (The record of
            // a held node was stamped with the thread's own place:
            // `/rows/3 | .n | ^/rows/1 | $.n | %` named `/rows/1::name`
            // as where "Aeneid" was read. The review of 2026-12-17,
            // commands-stdlib B8.)
            let mut read_at: Vec<crate::thread::prov::Origin> = Vec::new();
            let v = match c.topic.take() {
                // A node is a node however it arrives (ruling
                // 2026-11-18): a witness by number (`$$1 | %`)
                // and a field that holds a node answer the
                // record of its properties, as the thread's own
                // node does. (The value was read as rows with no
                // field names, and refused.)
                Some(Value::Node(n)) if reads_columns(&call.name) => {
                    let held = host.ext_at(crate::NodeId(n.id));
                    read_at.push(host.origin_at(&held));
                    record_of(&held)
                }
                // A list of nodes is the column view of the
                // nodes' records (ruling 2026-11-18): one record
                // of lists, an entry per node in the list's
                // order, null where a node lacks the property.
                // A node among records is read as its record; a
                // member that is neither is refused as before.
                Some(Value::List(items))
                    if reads_columns(&call.name)
                        && items.iter().any(|v| matches!(v, Value::Node(_))) =>
                {
                    let read: Vec<Value> = items
                        .iter()
                        .map(|v| match v {
                            Value::Node(n) => {
                                let held = host.ext_at(crate::NodeId(n.id));
                                read_at.push(host.origin_at(&held));
                                record_of(&held)
                            }
                            other => other.clone(),
                        })
                        .collect();
                    stdlib::apply_scalar(call, Value::list(read), &|e| host.scale_of(e))
                        .into_iter()
                        .next()
                        .unwrap_or(Value::Null)
                }
                Some(t) => stdlib::apply_scalar(call, t, &|e| host.scale_of(e))
                    .into_iter()
                    .next()
                    .unwrap_or(Value::Null),
                None if reads_columns(&call.name) => {
                    read_at.push(host.origin_at(&c.ext));
                    record_of(&c.ext)
                }
                // `| fields` on a node: its core field projections
                None if call.name == "fields" => Value::list(
                    crate::graph::navigate::CORE_FIELDS
                        .iter()
                        .map(|k| Value::projection(1, *k))
                        .collect(),
                ),
                None if matches!(call.name.as_str(), "@" | "rows") => {
                    record_refusal(format!(
                        "{}: a node has no row reading; '| %' reads its properties as a \
                         record, '| #' a tabula node as a table",
                        call.name
                    ));
                    Value::Null
                }
                // `| #` on a tabula node: read under the call's
                // --null / --locale, then the table options (-i,
                // -c, --header, -a) applied as on a table (the
                // document-tables round, 2026-11-08); --width has
                // no meaning on a node
                None => match table_read_options(call) {
                    Err(why) => {
                        record_refusal(format!("#: {why}"));
                        Value::Null
                    }
                    Ok(opts) => match host.node_table(&c.ext, &opts) {
                        Ok(t)
                            if !call.args.iter().any(|a| match a {
                                Arg::Opt { name, .. } => !is_read_option(name),
                                Arg::Lit(_) | Arg::Expr(_) => true,
                                _ => false,
                            }) =>
                        {
                            Value::table(t)
                        }
                        Ok(t) => stdlib::apply_scalar(
                            &without_read_options(call),
                            Value::table(t),
                            &|e| host.scale_of(e),
                        )
                        .into_iter()
                        .next()
                        .unwrap_or(Value::Null),
                        Err(why) => {
                            record_refusal(format!("#: {why}"));
                            Value::Null
                        }
                    },
                },
            };
            // A node read as the record of its properties (`| %`) is
            // the row read whole: one value with one origin, every
            // property of the node, so that a field read back names
            // the property (`/row[2] | % | :title` is
            // `/row[2]::title`).
            c.prov = if !read_at.is_empty() && matches!(v, Value::Record(_)) {
                let mut origins = Origins::default();
                for at in read_at {
                    origins.union(&Origins::of(crate::thread::prov::Origin {
                        field: Field::ALL,
                        ..at
                    }));
                }
                Prov::leaf(origins)
            } else {
                effective_prov(host, &c)
            };
            c.topic = Some(v);
            vec![c]
        })
        .collect()
}

/// `| &$.x!` / `| &$.x!!` — the held quarq applied on the capsa as
/// it stood before its push (the closure), `!!` with the topic and
/// the position recorded at the push (the frozen closure).
/// `apply_command`'s arm.
fn applier_command<H: Host>(
    r: &RegRef,
    shot: &bool,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    caps.into_iter()
        .enumerate()
        .flat_map(|(at, mut c)| {
            let Some(index) = crate::pipeline::register::recall_index(&c.register, r) else {
                record_refusal(format!(
                    "&{}{} applies a quarq held by one regula, and the reference names none",
                    crate::syntax::unparse::reg(r),
                    if *shot { "!!" } else { "!" }
                ));
                c.topic = Some(Value::Null);
                return vec![c];
            };
            // A projector is the simplest quarq (spec: Quarqs), and
            // the bare sigil reads one held: the two appliers read
            // it too (the review of 2026-11-10, pipeline F16: both
            // refused "the regula holds a projector"). It has no
            // body to run and captures nothing, so `!` reads it on
            // the applying cursor, as the bare sigil does, and `!!`
            // on the node the push stood at.
            if c.register[index].value.holds_projector() {
                let held = c.register[index].value.clone();
                let ext = if *shot {
                    if c.register[index].placed {
                        host.ext_at(crate::NodeId::from(c.register[index].site.position))
                    } else {
                        host.unplaced_ext()
                    }
                } else {
                    c.ext.clone()
                };
                let read = {
                    let scope = c.scope_unnumbered(None, outer);
                    crate::pipeline::operand::apply_held(host, &ext, held, trace, scope)
                };
                c.topic = Some(read);
                return vec![c];
            }
            let Value::Quarq(q) = c.register[index].value.clone() else {
                record_refusal(format!(
                    "&{}{} applies a quarq, and the regula holds {}",
                    crate::syntax::unparse::reg(r),
                    if *shot { "!!" } else { "!" },
                    stdlib::kind_of(&c.register[index].value)
                ));
                c.topic = Some(Value::Null);
                return vec![c];
            };
            let site = c.register[index].site.clone();
            let placed = c.register[index].placed;
            let applying = c.register.clone();
            let ext = c.ext.clone();
            c.register.truncate(index);
            if *shot {
                c.topic = q.at.as_deref().cloned();
                // the photograph stands where the push stood, and
                // nowhere where it stood on no node (the root was
                // read off the site's position, which names
                // nothing after a reduction)
                c.ext = if placed {
                    host.ext_at(crate::NodeId::from(site.position))
                } else {
                    host.unplaced_ext()
                };
            }
            let photograph = c.ext.clone();
            let mode = start_mode(std::slice::from_ref(&c));
            // the body runs on this one thread, which keeps its
            // number in the context (`$THREAD` read 1 on every
            // thread, the review of 2026-11-23)
            crate::pipeline::run::hand_ordinal_base(crate::pipeline::run::ordinal_base() + at);
            let mut out = apply_commands(&q.body, mode, 0, false, vec![c], host, trace, outer);
            for t in &mut out {
                // the applying thread's capsa back, the body's own
                // pushes after it
                let pushed = if t.register.len() > index {
                    t.register.split_off(index)
                } else {
                    Vec::new()
                };
                t.register = applying.clone();
                t.register.extend(pushed);
                // `!!` returns to where it applied, unless the body
                // walked: a body that navigates leaves its threads
                // where its walk ended (ruling 2026-11-10; every
                // thread was put back, so `q(/tags/*)` answered
                // the books)
                if *shot
                    && host.placed(&t.ext) == host.placed(&photograph)
                    && host.origin_at(&t.ext).position == host.origin_at(&photograph).position
                {
                    t.ext = ext.clone();
                }
            }
            out
        })
        .collect()
}

/// `| &$.x` — the held quarq spliced: its body runs as if written in
/// place (ruling 2026-11-10), on the whole context where every
/// thread holds the same quarq; threads holding different quarqs, or
/// a projector, are read each on its own. `apply_command`'s arm.
fn splice_command<H: Host>(
    r: &RegRef,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    if caps.len() > 1
        && let Value::Quarq(first) = recall(&caps[0].register, r)
        && caps[1..].iter().all(|c| {
            matches!(
                recall(&c.register, r),
                Value::Quarq(q)
                    if std::sync::Arc::ptr_eq(&q.body, &first.body)
                        || (q.source == first.source
                            && q.holes.is_empty()
                            && first.holes.is_empty())
            )
        })
    {
        let Value::Quarq(q) = recall(&caps[0].register, r) else {
            unreachable!("checked by the guard")
        };
        let mode = start_mode(&caps);
        return apply_commands(&q.body, mode, 0, false, caps, host, trace, outer);
    }
    caps.into_iter()
        .enumerate()
        .flat_map(|(i, mut c)| match recall(&c.register, r) {
            Value::Quarq(q) => {
                let mode = start_mode(std::slice::from_ref(&c));
                // threads holding different quarqs are read each
                // on its own, and each keeps its number
                crate::pipeline::run::hand_ordinal_base(crate::pipeline::run::ordinal_base() + i);
                apply_commands(&q.body, mode, 0, false, vec![c], host, trace, outer)
            }
            // a projector is the simplest quarq: read on the thread
            v if v.holds_projector() => {
                let read = {
                    let scope = c.scope_at(i + 1, peers, outer);
                    crate::pipeline::operand::apply_held(host, &c.ext, v, trace, scope)
                };
                c.topic = Some(read);
                vec![c]
            }
            other => {
                record_refusal(format!(
                    "&{} splices a quarq, and the regula holds {}",
                    crate::syntax::unparse::reg(r),
                    stdlib::kind_of(&other)
                ));
                c.topic = Some(Value::Null);
                vec![c]
            }
        })
        .collect()
}

/// The reducer a body is, where it is one of the kernels' five and
/// nothing else: `(sum)`, with no operand and no option, over the
/// neighbours' topics.
fn lone_reducer(body: &Operand) -> Option<crate::pipeline::window::Reducer> {
    let Operand::Piped { expr, commands } = body else {
        return None;
    };
    match (expr.as_ref(), commands.as_slice()) {
        (Operand::Seed, [Command::Func(call) | Command::Agg(call)]) if call.args.is_empty() => {
            crate::pipeline::window::Reducer::named(&call.name)
        }
        _ => None,
    }
}

/// `| .name@{selector}[span][condition](body)` — the windowed push
/// (the user's rulings of 2026-11-25), the third scope of the
/// aggregate push: for each thread the body is fed that thread's
/// neighbours within the span, and its answer is filed on that
/// thread alone. No thread is given members and no topic moves.
///
/// The neighbours are counted by their offsets from the thread in
/// the context's order, 0 the thread itself, inside the thread's
/// partition where a selector stands; what exists, at an edge. The
/// condition keeps of them those it holds for, read as a step's
/// predicate is: a node read and `$_` in it are the neighbour's, a
/// recall the thread's own. The body is an aggregate body over the
/// neighbours kept (its topic the list of their topics, a node read
/// reading every one, a reducer's `--of` each neighbour with its own
/// capsa), run once a thread with THAT thread's capsa, where the
/// whole-context body has the regulae its threads share. A single
/// offset feeds the body the one neighbour as a plain value: its
/// topic and its node the body's, null and nowhere where the context
/// has no thread at the offset or the condition leaves it out.
#[allow(clippy::too_many_arguments)]
fn windowed_push<H: Host>(
    name: &Option<String>,
    body: &Operand,
    regs: &[RegRef],
    window: &crate::syntax::ast::Window,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    use crate::syntax::ast::Span;
    // each thread's list, the threads of its partition in the
    // context's order, and its own place in it
    let n = caps.len();
    // a body's number is its thread's ordinal in the whole context,
    // whatever the window: the context's count goes with it
    let whole = match peers {
        Some(peers) => peers
            .counted()
            .map_or(crate::pipeline::Count::Handed, crate::pipeline::Count::Of),
        None => crate::pipeline::Count::of_context(n),
    };
    let mut lists: Vec<Vec<usize>> = Vec::new();
    let mut of: Vec<(usize, usize)> = vec![(0, 0); n];
    if regs.is_empty() {
        lists.push((0..n).collect());
        for (i, slot) in of.iter_mut().enumerate() {
            *slot = (0, i);
        }
    } else {
        let Some(groups) = partition_by(regs, &caps, host) else {
            return Vec::new();
        };
        for (g, (_, members)) in groups.into_iter().enumerate() {
            for (p, &i) in members.iter().enumerate() {
                of[i] = (g, p);
            }
            lists.push(members);
        }
    }
    // A lone reducer over the neighbours' topics, with no condition:
    // a kernel answers for a whole list in one pass where it promises
    // the body's answer, and declines where it does not
    // ([`crate::pipeline::window`]). (Values from a withheld property
    // go the body's way, which has its rules for them.)
    //
    // A run that tracks where its values were read goes the body's
    // way too: a kernel answers the value "to the bit" and no origin
    // with it. (The kernels were chosen with no look at the run, so
    // `.t@[..0](sum)` answered an empty provenance where `.t@[..0](sum
    // + 0)` answers the rows read, and `--prov` printed an empty line
    // under each result. A run that asks for no origins keeps the one
    // pass. The review of 2026-12-17, commands-stdlib W1.)
    let kernels: Vec<Option<Vec<Value>>> = match lone_reducer(body) {
        Some(reducer)
            if window.cond.is_none()
                && !caps.iter().any(|c| c.prov.origins.omitted)
                && !crate::thread::prov::tracking() =>
        {
            let scale = |unit: &str| host.scale_of(unit);
            lists
                .iter()
                .map(|list| {
                    let topics: Vec<Value> = list
                        .iter()
                        .map(|&j| crate::pipeline::effective_topic(&caps[j], host))
                        .collect();
                    crate::pipeline::window::reduce(reducer, window.span, &topics, &scale)
                })
                .collect()
        }
        _ => lists.iter().map(|_| None).collect(),
    };
    let mut filed: Vec<(Value, Prov)> = Vec::with_capacity(n);
    for (i, own) in caps.iter().enumerate() {
        let (li, p) = of[i];
        let list = &lists[li];
        if let Some(answers) = &kernels[li] {
            filed.push((answers[p].clone(), Prov::leaf(Default::default())));
            continue;
        }
        // a neighbour as this thread sees it: its node and its
        // topic, the thread's own capsa
        let seen = |j: usize| {
            let mut t = Thread::bare(caps[j].ext.bare(), caps[j].topic.clone());
            t.prov = caps[j].prov.clone();
            t.register = own.register.clone();
            t
        };
        let kept = |j: usize| match &window.cond {
            None => true,
            Some(cond) => {
                let t = seen(j);
                let scope = t.scope_at(i + 1, None, outer);
                host.exists_binding(&t.ext, &[cond], trace, scope)
            }
        };
        let (value, o) = match window.span {
            Span::One(k) => {
                let fed = match crate::pipeline::window::place(k, p, list.len())
                    .map(|at| list[at])
                    .filter(|&j| kept(j))
                {
                    Some(j) => seen(j),
                    // no thread at the offset, or one the condition
                    // leaves out: an absent neighbour
                    None => {
                        let mut t = Thread::bare(host.absent_ext(), Some(Value::Null));
                        t.register = own.register.clone();
                        t
                    }
                };
                let scope = fed.scope_at(i + 1, peers, outer);
                capture(|| operand_value(host, &fed.ext, body, trace, scope))
            }
            Span::Range(a, b) => {
                let members: Vec<Thread<H::Ext>> =
                    match crate::pipeline::window::bounds(a, b, p, list.len()) {
                        None => Vec::new(),
                        Some((lo, hi)) => list[lo..=hi]
                            .iter()
                            .copied()
                            .filter(|&j| kept(j))
                            .map(|j| caps[j].clone())
                            .collect(),
                    };
                // the body's thread, as the whole-context body's is
                // made ([`seed_capsa`]), with the thread's own capsa
                // where that one has the regulae its threads share
                let (topics, provs): (Vec<Value>, Vec<Prov>) = members
                    .iter()
                    .map(|c| match &c.topic {
                        Some(t) => (t.clone(), c.prov.clone()),
                        None => (
                            crate::pipeline::effective_topic(c, host),
                            host.prov_at(&c.ext),
                        ),
                    })
                    .unzip();
                let mut seed = Thread::bare(
                    // no neighbour in the span: the body reads the
                    // empty list, and stands where there is nothing
                    // to read
                    members
                        .first()
                        .map_or_else(|| host.absent_ext(), |c| c.ext.bare()),
                    Some(Value::list(topics)),
                );
                seed.prov = Prov::list(provs);
                seed.register = own.register.clone();
                let part = Peers::new(members);
                let scope = seed
                    .scope_at(i + 1, peers.is_some().then_some(&part), outer)
                    .among(whole)
                    .whole_of(&part.caps);
                capture(|| operand_value(host, &seed.ext, body, trace, scope))
            }
        };
        filed.push((value, Prov::leaf(o)));
    }
    caps.into_iter()
        .zip(filed)
        .map(|(mut c, (value, prov))| {
            c.register.push(Reg {
                prov,
                site: host.origin_at(&c.ext),
                placed: host.placed(&c.ext),
                name: name.clone(),
                value,
            });
            c
        })
        .collect()
}

/// `default(x)` — the topic, or `x` where it is null. `apply_command`'s arm.
pub(crate) fn default_command<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    caps.into_iter()
        .enumerate()
        .map(|(at, mut c)| {
            let topic = c.topic.take().unwrap_or(Value::Null);
            // the null guard broadcasts one level deep as `??` does
            // (draft 166): a structure's null items, fields or cells
            // take the fallback, the rest stand
            let holes = match &topic {
                Value::List(items) => items.iter().any(|v| matches!(v, Value::Null)),
                Value::Record(r) => r.iter().any(|(_, v)| matches!(v, Value::Null)),
                Value::Table(t) => t
                    .rows()
                    .flat_map(|r| r.iter())
                    .any(|v| matches!(v, Value::Null)),
                _ => false,
            };
            let taken = matches!(topic, Value::Null) || holes;
            let (v, o) = capture(|| {
                if taken {
                    let fallback = match call.args.first() {
                        Some(Arg::Lit(v)) => v.clone(),
                        Some(Arg::Expr(e)) => operand_scalar(
                            host,
                            &c.ext,
                            e,
                            trace,
                            // the thread's scope, its ordinals with it
                            // (`default($THREAD)` answered null), the
                            // topic aside: it is what is missing
                            Scope {
                                prov: None,
                                topic: None,
                                crossing: None,
                                walk: None,
                                ..c.scope_at(at + 1, peers, outer)
                            },
                        ),
                        _ => Value::Null,
                    };
                    if !holes {
                        return fallback;
                    }
                    let fill = |v: Value| {
                        if matches!(v, Value::Null) {
                            fallback.clone()
                        } else {
                            v
                        }
                    };
                    match topic {
                        Value::List(items) => {
                            Value::list(items.iter().cloned().map(fill).collect())
                        }
                        Value::Record(r) => Value::Record(r.map_values(fill)),
                        Value::Table(t) => {
                            let rows: Vec<Vec<Value>> =
                                t.rows().map(|row| row.iter().map(fill).collect()).collect();
                            match t.rebuild(rows) {
                                Ok(nt) => Value::table(nt),
                                Err(e) => {
                                    crate::pipeline::record_refusal(format!("default: {e}"));
                                    Value::Null
                                }
                            }
                        }
                        other => other,
                    }
                } else {
                    topic
                }
            });
            c.prov = if taken { Prov::leaf(o) } else { c.prov.flat() };
            c.topic = Some(v);
            c
        })
        .collect()
}

/// `%(...)` — the record built from the topic. `apply_command`'s arm.
pub(crate) fn record_with_command<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    caps.into_iter()
        .enumerate()
        .map(|(i, mut c)| {
            let scope = c.scope_at(i + 1, peers, outer);
            let built = match record_fields_prov(&call.args, host, &c.ext, trace, scope) {
                Ok(f) => f,
                Err(why) => {
                    crate::pipeline::record_refusal(why);
                    c.topic = Some(Value::Null);
                    return c;
                }
            };
            let mut fields = named_register_fields(&c.register);
            let mut parts = named_register_parts(&c.register);
            for (name, value, p) in built {
                match fields.iter_mut().find(|(n, _)| n == &name) {
                    Some((_, v)) => *v = value,
                    None => fields.push((name.clone(), value)),
                }
                match parts.iter_mut().find(|(n, _)| n == &name) {
                    Some((_, q)) => *q = p,
                    None => parts.push((name, p)),
                }
            }
            c.topic = Some(Value::Record(fields.into()));
            c.prov = Prov::record(parts);
            c
        })
        .collect()
}

/// Whether a command's input is a list by its kind: a reducer, a
/// selection by key, an association. (The commands that read a
/// structure and a lone value alike, `type`, `keys`, `json`, are the
/// inventory's kind `both` and are not among them.)
pub(crate) fn takes_a_list(name: &str) -> bool {
    use crate::syntax::registry::{Kind, Layer};
    crate::syntax::registry::spec(name).is_some_and(|s| {
        matches!(s.kind, Kind::Reducing | Kind::Thread | Kind::Assoc) && s.layer == Layer::Value
    })
}

/// The commands whose input is a table or a record, the reshapes and
/// the renderings of one among them: a null topic is the missing
/// table or the missing record, and they answer null to it with no
/// warning, as a list command does to the missing list (the user's
/// ruling AS244 of 2026-12-10; spec: sec:lone-value; the inventory's
/// on-null cell says null for each, which a test holds). A value of
/// another kind is refused by kind as it was. In the names' order,
/// for the search.
pub(crate) const NULL_FOR_NULL: &[&str] = &[
    "atrep",
    "autocast",
    "autoindex",
    "cell",
    "columns",
    "conllu",
    "copy",
    "correlate",
    "csv",
    "dim",
    "explode",
    "fields",
    "header-to-row",
    "html",
    "keys",
    "markdown",
    "melt",
    "pivot",
    "rename",
    "row-to-header",
    "stack",
    "transpose",
    "tree",
    "unstack",
    "values",
    "xml",
];

/// Whether a null topic is the command's missing input, to which it
/// answers null: a list command (AS233), a table's or a record's
/// (AS244), and the bare `%`, the row read whole. With items `%` is
/// the record its items make, whatever the topic.
pub(crate) fn null_for_a_null_topic(call: &FnCall) -> bool {
    if takes_a_list(&call.name) {
        return true;
    }
    let Some(spec) = crate::syntax::registry::spec(&call.name) else {
        return false;
    };
    match spec.name {
        "%" => !call
            .args
            .iter()
            .any(|a| !matches!(a, crate::syntax::ast::Arg::Opt { .. })),
        name => NULL_FOR_NULL.binary_search(&name).is_ok(),
    }
}

/// Whether a value is what a list command reads as it stands: a
/// list, a record (its fields), a table (its rows).
pub(crate) fn iterable(v: &Value) -> bool {
    matches!(
        v,
        Value::List(_) | Value::Record(_) | Value::Table(_) | Value::Foreign(_)
    )
}

/// NOT_A_LIST (the user's ruling of 2026-11-26): after the plain
/// pipe a command whose input is a list reads each thread's topic,
/// and a topic that is no list, record or table is read as a list of
/// one: `= 5 | count` is 1, `/books/* | sort` sorts nothing, `::n |
/// sum` is each `n` again. The answers stay; the run warns once for
/// the command, counting such threads and showing the first. Under
/// the map pipe an item is the command's topic by that pipe's own
/// rule, and nothing is told: of the pipe's own command, and of the
/// first command of a tail that command seeds with the item
/// (`$| %(s = sum; m = mean)` was told of `sum` and of `mean`, in the
/// plain pipe's words, where `$| sum` is told nothing).
fn lone_values_of_a_list_command<H: Host>(call: &FnCall, caps: &[Thread<H::Ext>], host: &H) {
    if !takes_a_list(&call.name)
        || crate::pipeline::run::items_of().is_some()
        || crate::pipeline::run::head_of_item()
    {
        return;
    }
    // the value a call form took for the input was told of by the
    // form
    // (the regula the value was read from, where it was: the
    // remedy names the list view at its push)
    let regula = crate::value::ambient::take_lone_from();
    if crate::value::ambient::take_call_form_told() {
        return;
    }
    for c in caps {
        match &c.topic {
            Some(v) if iterable(v) => {}
            Some(v) => crate::value::ambient::record_not_a_list(
                || crate::syntax::unparse::fn_call_text(call),
                None,
                regula.clone(),
                || v.to_quarb(),
            ),
            // a node with nothing projected under a reducer of
            // values is told as that (NOT_A_VALUE)
            None if reduces_values(&call.name) && unprojected(c, host) => {}
            None => crate::value::ambient::record_not_a_list(
                || crate::syntax::unparse::fn_call_text(call),
                None,
                None,
                || node_path(c, host),
            ),
        }
    }
}

/// An aggregate name used as a per-thread command over a list topic. `apply_command`'s arm.
pub(crate) fn agg_as_func_command<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    // a reducer of values on a thread standing on a node with nothing
    // projected reduces a null (NOT_A_VALUE), as after `@|`
    if reduces_values(&call.name) {
        // (what it answers there: null, or for the ones that make
        // something of a null, `@()`, 1, a record of nulls, the
        // null read)
        let unread = match call.name.as_str() {
            "bigrams" | "trigrams" | "skipgrams" | "nulls" | "describe" => {
                crate::value::ambient::Unread::ReadNull
            }
            _ => crate::value::ambient::Unread::Null,
        };
        for c in caps.iter().filter(|c| unprojected(c, host)) {
            crate::value::ambient::record_unprojected(
                &call.name,
                "|",
                unread,
                || crate::syntax::unparse::fn_call_text(call),
                || node_path(c, host),
            );
        }
    }
    let stripped = call.without_of();
    let of = call.of_expr();
    let call = if of.is_some() { &stripped } else { call };
    // `| #` on one document table (a tabula node, or its thead /
    // tbody / tfoot): the node read as a table under the call's
    // --null / --locale, the table options then applied as on a
    // table (the document-tables round, 2026-11-08). Several tables
    // in the stream, or nodes that are no table, take the record
    // path below.
    if call.name == "#"
        && caps.len() == 1
        && caps[0].topic.is_none()
        && host.is_table_node(&caps[0].ext)
    {
        let mut c = caps.into_iter().next().expect("one");
        let read = table_read_options(call).and_then(|opts| host.node_table(&c.ext, &opts));
        // the table options (-i, -c, --header, -a) apply as on a
        // table; a bare `| #` keeps the table as read, its row-header
        // index with it
        // (the header list, the width and a computed header ride as
        // the call's literal or expression, not as named options)
        let has_table_options = call.args.iter().any(|a| match a {
            Arg::Opt { name, .. } => !is_read_option(name),
            Arg::Lit(_) | Arg::Expr(_) => true,
            _ => false,
        });
        let table_call = without_read_options(call);
        c.topic = Some(match read {
            Ok(t) if !has_table_options => Value::table(t),
            Ok(t) => stdlib::apply_scalar(&table_call, Value::table(t), &|e| host.scale_of(e))
                .into_iter()
                .next()
                .unwrap_or(Value::Null),
            Err(why) => {
                record_refusal(format!("#: {why}"));
                Value::Null
            }
        });
        c.prov = c.prov.flat();
        c.members = crate::thread::Members::None;
        return vec![c];
    }
    // `| sample`, `| shuffle` on each thread's list: a stream of its
    // own per thread, by its position (spec: Random Values)
    let seated = matches!(call.name.as_str(), "sample" | "shuffle")
        && (caps.len() > 1 || crate::pipeline::with_run(|s| s.random_seat.is_none()));
    caps.into_iter()
        .enumerate()
        .map(|(at, mut c)| {
            let _position =
                seated.then(|| crate::pipeline::random_seat(at as u64 + 1));
            // `| mean(--by=:Sex)` — the grouped reduction (ruling
            // 2026-11-05): the table's rows grouped by the key
            // column(s), one row per distinct key in order of first
            // appearance; every other column reduced as the reducer
            // reduces it alone, named `col_reducer`; `--of=expr` the
            // one expression per group instead. The answer is a
            // table indexed by the keys; an index the input had is
            // dropped unless `--by` names it.
            if let Some(keys) = by_option(call, &|e| {
                operand_scalar(host, &c.ext, e, trace, c.scope_at(at + 1, peers, outer))
            }) {
                let topic = c.topic.take();
                let scope = c.scope_at(at + 1, peers, outer);
                let grouped = match topic {
                    Some(Value::Table(t)) => grouped_reduction(call, of, &t, &keys, host, &c.ext, trace, scope),
                    Some(topic @ Value::List(_)) => match {
                        let shape = whole_rows_shape(host, &c.prov, &topic);
                        stdlib::table_reading_shaped(topic, shape.as_deref())
                    } {
                        Ok(Value::Table(t)) => grouped_reduction(call, of, &t, &keys, host, &c.ext, trace, scope),
                        _ => Err("--by groups the rows of a table; the list is no table (records of one shape make one)".into()),
                    },
                    other => Err(format!(
                        "--by groups the rows of a table, not {}",
                        match &other {
                            Some(v) => stdlib::kind_of(v),
                            None => "a node".to_string(),
                        }
                    )),
                };
                c.topic = Some(match grouped {
                    Ok(v) => v,
                    Err(why) => {
                        record_refusal(format!("{}: {why}", call.name));
                        Value::Null
                    }
                });
                c.prov = c.prov.flat();
                c.members = crate::thread::Members::None;
                return c;
            }
            // The reducers over structures (draft 164): a record's
            // values, a table's columns into a record; `count` of
            // a record's fields and a table's rows.
            if of.is_none()
                && let Some(topic @ (Value::Record(_) | Value::Table(_) | Value::List(_))) =
                    &c.topic
                && let Some(v) = stdlib::reduce_structure(call, topic, &|e| host.scale_of(e))
            {
                c.topic = Some(v);
                c.prov = c.prov.flat();
                c.members = crate::thread::Members::None;
                return c;
            }
            // `| #` on a list topic reads it as rows however many items
            // it holds, a list of one included (spec: List
            // Construction, draft 166); the column view is a bare
            // record topic's
            // `| #(-c=$.cols)`: an option holding an expression reads it
            // in the thread's scope (ruling 2026-11-06)
            let resolved_hash;
            let call = if call.name == "#"
                && call.args.iter().any(
                    |a| matches!(a, Arg::Opt { value: Some(v), .. } if !matches!(v, Operand::Lit(_))),
                )
            {
                resolved_hash = resolve_options(call, host, &c.ext, trace, c.scope_at(at + 1, peers, outer));
                &resolved_hash
            } else {
                call
            };
            if call.name == "#"
                && of.is_none()
                && matches!(c.topic, Some(Value::List(_)))
                && let Some(l) = c.topic.take()
            {
                let shape = whole_rows_shape(host, &c.prov, &l);
                c.topic = Some(match stdlib::table_command_shaped(call, l, shape.as_deref()) {
                    Ok(v) => v,
                    Err(why) => {
                        record_refusal(format!("#: {why}"));
                        Value::Null
                    }
                });
                // A table folded from records keeps a part for each
                // row, and in it one for each cell (the user's ruling
                // of 2026-12-05, AS111: a table whose cells were each
                // read has a list for each cell): the bare `| #` lays
                // the items out as rows in their order, so the list's
                // parts are the table's. An option may pick, order or
                // label rows and columns, and the table then answers
                // the whole's origins, as it did.
                let rows_as_items = call.args.is_empty()
                    && matches!(&c.topic, Some(Value::Table(t)) if t.n_rows() == c.prov.parts.len());
                if !rows_as_items {
                    c.prov = c.prov.flat();
                }
                c.members = crate::thread::Members::None;
                return c;
            }
            // whether the reducer stands on a list: its ordering
            // and cutting commands then answer a list
            let on_a_list = matches!(c.topic, Some(Value::List(_))) || c.has_members(outer);
            // the topic is one list, whose items the reducer is handed
            let on_one_list =
                matches!(c.topic, Some(Value::List(_))) && !c.has_members(outer) && of.is_none();
            // the list view always answers a list (rulings of
            // 2026-11-22: a table read as rows is the list of its
            // rows, of one row too; "| @ and @| @ should always
            // return a list"): the thread's topic through
            // `stdlib::list_view`. A group's thread reduces its
            // members below, and keeps the list there too.
            let rows_view = matches!(call.name.as_str(), "rows" | "@");
            if rows_view
                && of.is_none()
                && !c.has_members(outer)
                && let Some(topic) = c.topic.take()
            {
                c.topic = Some(match stdlib::list_view(topic) {
                    Ok(v) => v,
                    Err(why) => {
                        record_refusal(format!("{}: {why}", call.name));
                        Value::Null
                    }
                });
                // (a list read as a list, a table as the list of its
                // rows: an item for each part, in their order, so the
                // parts stay with the items)
                let items_as_parts = matches!(
                    &c.topic,
                    Some(Value::List(items)) if !items.is_empty() && items.len() == c.prov.parts.len()
                );
                if !items_as_parts {
                    c.prov = c.prov.flat();
                }
                return c;
            }
            // what `--of=` read on each member, in a run that tracks
            // its values' origins: the reduction's answer is made of
            // those reads (spec: Provenance of a Value, "a read of a
            // property records the property's name with the
            // coordinate"). It took the thread's own provenance, in
            // a body fed its group the members' nodes with no
            // property, and `max` named every member (lang's
            // findings P6 and P7 of 2026-12-07).
            let mut read_on: Option<Vec<Origins>> = None;
            let items = match of {
                // `| sum(--of=:n)` after `group`: the expression is
                // read on each member in turn (each its own thread),
                // or on each item of a list topic as the topic, a
                // table's rows, a record's values (draft 164).
                // a bare column read over a table: the column's cells
                // as the values, no record per row (the columnar round)
                Some(expr)
                    if !c.has_members(outer)
                        && matches!(&c.topic, Some(Value::Table(t)) if bare_column(expr, t).is_some()) =>
                {
                    let Some(Value::Table(t)) = c.topic.take() else {
                        unreachable!("matched a table topic")
                    };
                    let j = bare_column(expr, &t).expect("matched a column");
                    t.column_cells(j)
                }
                // `sort(--of=…)` answers a list's sorted values; on a
                // record it would lose the keys (ruling 2026-11-11)
                Some(_)
                    if call.name == "sort"
                        && !c.has_members(outer)
                        && matches!(c.topic, Some(Value::Record(_))) =>
                {
                    record_refusal(
                        "sort: --of orders the values of a list; a record's fields sort by \
                         key, or by value under -v (--value)"
                            .into(),
                    );
                    return c;
                }
                // the members are the scope's: the expression is read
                // on each where it stands, and none is copied (the
                // seed of a body fed its context as a whole held a
                // copy of its whole group for this one read)
                Some(expr) if c.members_of_scope() => {
                    c.members = crate::thread::Members::None;
                    c.topic.take();
                    let (values, origins) = of_values_in_place(
                        expr,
                        outer.map_or(&[], |o| o.members),
                        host,
                        trace,
                        outer,
                        peers,
                    );
                    read_on = origins;
                    values
                }
                Some(expr) => {
                    let members = c.take_members(outer);
                    // a table's rows stand as records: the expression's
                    // read of a column the table lacks is refused
                    // (ruling 2026-11-11)
                    let rows_of: Option<(Vec<String>, bool)> = match &c.topic {
                        Some(Value::Table(t)) if members.is_empty() => Some((
                            (0..t.width()).map(|j| t.column_name(j)).collect(),
                            t.header.is_some(),
                        )),
                        _ => None,
                    };
                    // (the kinds of the columns, for the reads of a
                    // row's cell: a list column takes the list sigil)
                    let rows_table = match &c.topic {
                        Some(Value::Table(t)) if members.is_empty() => Some(t.clone()),
                        _ => None,
                    };
                    let threads: Vec<Thread<H::Ext>> = if !members.is_empty() {
                        c.topic.take();
                        members
                    } else {
                        let topic = c.topic.take();
                        let as_thread = |topic: Option<Value>, prov: Prov| c.with_topic(topic, prov);
                        match topic {
                            Some(l @ Value::List(_)) => l
                                .into_items()
                                .unwrap_or_default()
                                .into_iter()
                                .enumerate()
                                .map(|(i, v)| as_thread(Some(v), c.prov.item(i)))
                                .collect(),
                            Some(Value::Table(t)) => t
                                .as_ref()
                                .clone()
                                .into_records()
                                .into_items()
                                .unwrap_or_default()
                                .into_iter()
                                .enumerate()
                                .map(|(i, v)| as_thread(Some(v), c.prov.item(i)))
                                .collect(),
                            Some(Value::Record(fields)) => fields
                                .into_iter()
                                .map(|(k, v)| {
                                    let prov = c.prov.part(&k);
                                    as_thread(Some(v), prov)
                                })
                                .collect(),
                            Some(other) => vec![as_thread(Some(other), c.prov.clone())],
                            None => vec![as_thread(None, c.prov.clone())],
                        }
                    };
                    let read = || of_values(expr, threads, host, trace, outer, peers);
                    let read = match (rows_of, rows_table) {
                        (Some((columns, headed)), Some(t)) => {
                            crate::pipeline::run::with_table_kinds(&t, || {
                                crate::pipeline::run::with_table_rows(columns, headed, read)
                            })
                        }
                        (Some((columns, headed)), None) => {
                            crate::pipeline::run::with_table_rows(columns, headed, read)
                        }
                        (None, _) => read(),
                    };
                    if crate::thread::prov::tracking() {
                        read_on = Some(read.iter().map(|t| t.prov.origins.clone()).collect());
                    }
                    read.into_iter()
                        .map(|t| t.topic.unwrap_or(Value::Null))
                        .collect()
                }
                None => match c.topic.take() {
                    // `join` over a null topic is null, as the other
                    // reductions over nothing are: a null has no
                    // values to join, where a list of one null joins
                    // its one empty item
                    Some(Value::Null) if call.name == "join" => {
                        c.topic = Some(Value::Null);
                        c.prov = c.prov.flat();
                        c.members = crate::thread::Members::None;
                        return c;
                    }
                    // `| type` names the value in front of it, a list
                    // of one included (spec: List Construction, draft
                    // 166: a list of one item is a list)
                    Some(l @ Value::List(_)) if call.name == "type" => vec![l],
                    Some(l @ Value::List(_)) => l.into_items().unwrap_or_default(),
                    // a record topic takes ordinals as a list of its
                    // fields does (ruling 2026-11-05): `| first` its
                    // first value, `| first(n)` the record of n; a list
                    // of one record stays the list, its item the answer
                    // and `| sort` its fields by key, by value under
                    // `-v` (ruling 2026-11-11); `| reverse` its fields
                    // in reverse order, as `sort` orders them (ruling
                    // 2026-11-12: it answered the record unchanged)
                    Some(Value::Record(r))
                        if matches!(call.name.as_str(), "first" | "last" | "sort" | "reverse")
                            && let Some(v) = stdlib::record_order_reading(
                                call,
                                &r,
                                &|e| host.scale_of(e),
                            ) =>
                    {
                        c.topic = Some(v);
                        c.prov = c.prov.flat();
                        c.members = crate::thread::Members::None;
                        return c;
                    }
                    // a value that is no list, no record and no table
                    // has no fields, keys or values, and is refused by
                    // its own kind: it went on as a list of one, and
                    // the refusal named text or a number "a list"
                    Some(other)
                        if matches!(call.name.as_str(), "keys" | "values" | "fields")
                            && !matches!(
                                other,
                                Value::Null
                                    | Value::List(_)
                                    | Value::Record(_)
                                    | Value::Table(_)
                                    | Value::Foreign(_)
                            ) =>
                    {
                        let read = match call.name.as_str() {
                            "keys" => stdlib::keys_reading(other),
                            "values" => stdlib::values_reading(other),
                            _ => stdlib::fields_reading(other),
                        };
                        c.topic = Some(read.unwrap_or_else(|why| {
                            record_refusal(format!("{}: {why}", call.name));
                            Value::Null
                        }));
                        c.prov = c.prov.flat();
                        c.members = crate::thread::Members::None;
                        return c;
                    }
                    Some(other) => vec![other],
                    None => vec![crate::pipeline::effective_topic(&c, host)],
                },
            };
            // `combinations($.k)`: a size written as an expression
            // is read in the thread's scope
            let sized;
            let unread = |a: &Arg| {
                matches!(a, Arg::Expr(_))
                    || matches!(a, Arg::Opt { value: Some(v), .. } if !matches!(v, Operand::Lit(_)))
            };
            let call = if matches!(
                call.name.as_str(),
                "combinations" | "permutations" | "sample" | "shuffle"
            ) && call.args.iter().any(unread)
            {
                sized = FnCall {
                    headless: call.headless,
                    name: call.name.clone(),
                    args: call
                        .args
                        .iter()
                        .map(|a| match a {
                            Arg::Expr(e) => Arg::Lit(operand_scalar(
                                host,
                                &c.ext,
                                e,
                                trace,
                                c.scope_at(at + 1, peers, outer),
                            )),
                            // `sample(--share=$.x)`, `shuffle(--seed=$.s)`
                            Arg::Opt {
                                name,
                                value: Some(e),
                            } if !matches!(e, Operand::Lit(_)) => Arg::Opt {
                                name: name.clone(),
                                value: Some(Operand::Lit(operand_scalar(
                                    host,
                                    &c.ext,
                                    e,
                                    trace,
                                    c.scope_at(at + 1, peers, outer),
                                ))),
                            },
                            other => other.clone(),
                        })
                        .collect(),
                };
                &sized
            } else {
                call
            };
            // One list that holds lists and nothing the reducer
            // takes: refused here, with the two forms that reduce a
            // list of lists. The context's refusal names the forms
            // for threads that hold lists, and the first of them is
            // `| sum`, the spelling refused here.
            if on_one_list
                && let Some(taken) =
                    stdlib::lists_and_nothing_taken(&call.name, &items, &|e| host.scale_of(e))
            {
                let name = &call.name;
                record_refusal(format!(
                    "{name}: the list holds lists, not {taken} — '$| {name}' reduces each \
                     list, '| flatten | {name}' reduces all their items"
                ));
                c.topic = Some(Value::Null);
                c.prov = c.prov.flat();
                c.members = crate::thread::Members::None;
                return c;
            }
            // A reduction that hands back one of its inputs keeps
            // that input's origins and no other's, as after `@|`
            // (spec: Provenance of a Value; the manual, Anchoring on
            // an Id): `max` and `min` the first input equal to the
            // answer, `first` and `last` with no count the input at
            // that end. The inputs are what `--of=` read on each
            // member, or the items of a list held as one value with
            // a part an item (`@| @ | max` named all four cells,
            // lang's finding of 2026-12-07). Kept in a run that
            // tracks its values' origins alone.
            let picks = crate::thread::prov::tracking()
                && match call.name.as_str() {
                    "max" | "min" => true,
                    "first" | "last" => call.args.is_empty(),
                    _ => false,
                }
                && (read_on.is_some() || on_one_list && c.prov.parts.len() == items.len());
            let picked_from = if picks { items.clone() } else { Vec::new() };
            // (`values` read off one record, for its answer's parts)
            let of_a_record = call.name == "values"
                && crate::thread::prov::tracking()
                && matches!(items.as_slice(), [Value::Record(_)]);
            // `cell(i; j)` hands back one cell of a table: the row's
            // own part for the column, and no other row's origins
            // (AS158).
            let mut of_a_cell = match items.as_slice() {
                [Value::Table(t)]
                    if call.name == "cell"
                        && crate::thread::prov::tracking()
                        && c.prov.parts.is_list() =>
                {
                    cell_prov(&c.prov, t, call)
                }
                _ => None,
            };
            // An order or a selection of one list's items: the place
            // each answered item had, where the list keeps a part an
            // item (AS115 (b)). Held with the items, which the command
            // takes.
            let ordered = (crate::thread::prov::tracking()
                && on_one_list
                && read_on.is_none()
                && !picks
                && !items.is_empty()
                && c.prov.parts.len() == items.len())
            .then(|| stdlib::ordered_places(call, &items, &|e| host.scale_of(e)))
            .flatten()
            .map(|places| (places, items.clone()));
            let mut out = stdlib::apply(call, items, &|e| host.scale_of(e));
            // (the places are the answer's own: each answered item is
            // the item that stood there)
            let mut ordered = ordered
                .filter(|(places, given)| {
                    places.len() == out.len()
                        && places.iter().zip(&out).all(|(at, v)| given[*at] == *v)
                })
                .map(|(places, _)| places);
            c.topic = Some(match out.len() {
                // a reducer that answers a list keeps it, of one
                // member as of several; a table's rows drawn or
                // ordered are the one table
                1 if !(stdlib::answers_a_list(&call.name)
                    || on_a_list && stdlib::keeps_a_list(call)
                    || rows_view)
                    || matches!(out[0], Value::Table(_)) =>
                {
                    out.pop().expect("len checked")
                }
                _ => Value::list(out),
            });
            let picked = match (picked_from.len(), call.name.as_str()) {
                (0, _) => None,
                (_, "first") => Some(0),
                (n, "last") => Some(n - 1),
                _ => c
                    .topic
                    .as_ref()
                    .and_then(|v| picked_from.iter().position(|t| t == v)),
            };
            c.prov = match (read_on, picked) {
                // what `--of=` read on the input handed back
                (Some(reads), Some(i)) if i < reads.len() => Prov::leaf(reads[i].clone()),
                // a computed reduction keeps the union of the reads
                (Some(reads), _) => {
                    let mut all = Origins::default();
                    for o in &reads {
                        all.union(o);
                    }
                    Prov::leaf(all)
                }
                // the item handed back, with the parts it has
                (None, Some(i)) => c.prov.item(i),
                (None, None) if of_a_cell.is_some() => of_a_cell.take().expect("checked"),
                // the items in their new order, each with its part
                (None, None)
                    if ordered.is_some() && matches!(&c.topic, Some(Value::List(_))) =>
                {
                    c.prov.picked(&ordered.take().expect("checked"))
                }
                // `values` of a record: the list of its fields'
                // values, each with its field's part, in the
                // record's order (it answered the record's whole
                // list for every item, lang's finding P3)
                (None, None)
                    if of_a_record
                        && !c.prov.parts.is_empty()
                        && matches!(&c.topic, Some(Value::List(l)) if l.len() == c.prov.parts.len()) =>
                {
                    Prov::list(c.prov.parts.iter().map(|(_, part)| part.clone()).collect())
                }
                (None, None) => c.prov.flat(),
            };
            c.members = crate::thread::Members::None;
            c
        })
        .collect()
}

/// `.:name(body)` / `.:%` — `apply_command`'s arm: the wrapped push,
/// then the attachment of what it pushed to the node each thread
/// stands at — the regula under the name, or every regula the
/// fields push made — committed as the command's (spec: Attached
/// Regulae). A thread standing nowhere (after the aggregation pipe) has no
/// node to attach to and refuses; threads standing at one node must
/// agree (`commit`).
pub(crate) fn attach_command<H: Host>(
    name: Option<&str>,
    inner: &Command,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    let before: Vec<usize> = caps.iter().map(|c| c.register.len()).collect();
    let out = apply_command(inner, caps, host, trace, outer);
    let shown = name.map_or(".:%".to_string(), |n| format!(".:{n}"));
    for (i, c) in out.iter().enumerate() {
        if host.node_ref(&c.ext).is_none() {
            record_refusal(format!(
                "'{shown}' attaches to the node the thread stands at, and this thread stands nowhere \
                 (after the aggregation pipe): navigate to a node before attaching"
            ));
            return Vec::new();
        }
        let pushed: Vec<&Reg> = match name {
            Some(n) => c
                .register
                .iter()
                .rev()
                .find(|r| r.name.as_deref() == Some(n))
                .into_iter()
                .collect(),
            // every regula this command pushed: the fields push
            // neither forks nor drops a thread, so the registers
            // line up with the input's
            None => c.register[before.get(i).copied().unwrap_or(0).min(c.register.len())..]
                .iter()
                .filter(|r| r.name.is_some())
                .collect(),
        };
        for r in pushed {
            attach(
                c.ext.key(),
                Attached {
                    name: r.name.clone().expect("named"),
                    value: r.value.clone(),
                    prov: r.prov.clone(),
                },
            );
        }
    }
    let same = |a: &Value, b: &Value| crate::stdlib::compare::value_eq(a, b, &|e| host.scale_of(e));
    match commit::<<H::Ext as Attachment>::Key>(&same) {
        Ok(_) => out,
        Err(why) => {
            record_refusal(why);
            Vec::new()
        }
    }
}

/// `| repeat(...)` — the iteration command. `apply_command`'s arm.
pub(crate) fn repeat_command<H: Host>(
    inner: &Command,
    min: &usize,
    max: &Option<usize>,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    let mut caps = caps;
    // The bound holds here as in a path quantifier: a written
    // ceiling stands whatever the bound (ruling 2026-11-28), up to
    // the most one may ask; an open loop runs to the bound, and
    // one whose minimum is above it is refused up front.
    let n_max = host.quantifier_bound();
    if let Some(n) = max {
        if !crate::pipeline::ceiling_stands(*n, n_max) {
            crate::value::ambient::record_refusal_coded(
                crate::diagnostic::QUANTIFIER_BOUND,
                "the loop",
                format!(
                    "the loop's explicit ceiling ({n}) exceeds the most a written ceiling \
                     may ask ({}) and the quantifier bound ({n_max}); raise \
                     --quantifier-bound",
                    crate::pipeline::WRITTEN_CEILING
                ),
            );
            return Vec::new();
        }
    } else if *min > n_max {
        crate::value::ambient::record_refusal_coded(
            crate::diagnostic::QUANTIFIER_BOUND,
            "the loop",
            format!(
                "the loop's minimum ({min}) exceeds the quantifier bound ({n_max}), which \
                 guards an open loop: write a ceiling, '{}' (a written ceiling stands \
                 above the bound), or raise --quantifier-bound",
                crate::pipeline::ceiling_form(*min)
            ),
        );
        return Vec::new();
    }
    let limit = max.unwrap_or(n_max);
    let exact = *max == Some(*min);
    // An open loop (`{m;}`) runs to the bound; reaching it with the
    // threads still changing is the quantifier's refusal (spec:
    // Quantifier bound), never a silent trail. A written ceiling,
    // inside the bound or above it, is the user's ask: complete at
    // n, silent.
    let open = max.is_none();
    let signature = |caps: &[Thread<H::Ext>]| -> Vec<RoundState<<H::Ext as Attachment>::Key>> {
        caps.iter()
            .map(|c| {
                let key = c.ext.key();
                let attached = attached_fields(&key);
                (
                    key,
                    c.topic.clone(),
                    crate::pipeline::register::named_register_all(&c.register),
                    crate::pipeline::register::latest_unnamed(&c.register),
                    attached,
                )
            })
            .collect()
    };
    // the walks that enclose the push: those in scope around the
    // pipeline, and the one its threads have just ended (a push
    // right after a quantified group)
    let enclosing = {
        use crate::thread::WalkLevels;
        outer.map_or(0, |o| o.walk_levels())
            + caps
                .iter()
                .filter_map(|c| c.ext.walk_facts())
                .map(|w| w.rounds().len())
                .max()
                .unwrap_or(0)
    };
    let mut round = 0;
    let mut moving = false;
    while round < limit {
        let forced = exact || round < *min;
        let before = if !forced || (open && round + 1 == limit) {
            Some(signature(&caps))
        } else {
            None
        };
        // the round is the body's `$iter` (ruling 2026-11-21)
        caps = crate::pipeline::run::with_quantifier(
            crate::pipeline::run::QFrame::Push {
                round: round + 1,
                enclosing,
            },
            || apply_command(inner, caps, host, trace, outer),
        );
        round += 1;
        if let Some(b) = before {
            let same = b == signature(&caps);
            moving = !same;
            if same && !forced {
                break;
            }
        }
    }
    if open && round == limit && moving {
        crate::value::ambient::record_refusal_coded(
            crate::diagnostic::QUANTIFIER_BOUND,
            "the loop",
            format!(
                "the push is still moving at the quantifier bound ({n_max}): {limit} rounds \
                 ran and the last still changed the capsae; give the loop a ceiling, '{}', \
                 to stop there (a written ceiling stands above the bound), or raise \
                 --quantifier-bound",
                crate::pipeline::ceiling_form(*min)
            ),
        );
        return Vec::new();
    }
    caps
}

/// `| (body)` — a subcontext run per thread. `apply_command`'s arm.
pub(crate) fn subcontext_command<H: Host>(
    name: &Option<String>,
    body: &Query,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    caps.into_iter()
        .enumerate()
        .map(|(i, mut c)| {
            // The body sees this thread as its enclosing scope:
            // `$.name` / `$$_` / `$$THREAD` reach it (correlated
            // subqueries).
            let scope = c.scope_at(i + 1, peers, outer);
            let (value, prov) = host.subcontext_traced(body, &c.ext, trace, Some(&scope));
            c.register.push(Reg {
                prov,
                site: host.origin_at(&c.ext),
                placed: host.placed(&c.ext),
                name: name.clone(),
                value,
            });
            // The cursor is untouched: the topic that came down
            // the pipe stays, the body's value waits in the capsa
            // (spec: Def Capsa). The push still returns the thread
            // to navigation mode (see ExprPush).
            c
        })
        .collect()
}

/// `| expr` — an expression over the topic. `apply_command`'s arm.
pub(crate) fn expr_command<H: Host>(
    expr: &Operand,
    value_mode: bool,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    expr_command_at(
        expr, value_mode, None, caps, None, host, trace, outer, peers,
    )
}

/// The record a projector over the topic builds, `| %(::title; y =
/// ::year)`: its constructor's call.
///
/// None where a projector stands in the shape as a value. A typed
/// item of a shape written after the colon is one (`$_:%(::Age<float>)`,
/// `/row:%(::Age<float>)`: the parser folds it to the typed projector,
/// see `fold_typed`), at any depth of the shape. The record built
/// holds that projector, and the projection operator's own evaluation
/// reads it on the node, which walks the value built. Built here the
/// record was handed on with the projector in it, `%(Age =
/// ::Age<float>)`: on the explicit topic since this path was added
/// (dev 4ca789bd), and glued to a path since the glued projector
/// became the pipeline's first command (dev e3fc8904; lang's finding
/// of 2026-12-08 on the manual's own example).
fn short_record(expr: &Operand) -> Option<&FnCall> {
    use crate::syntax::ast::ProjShape;
    let Operand::Projected {
        base,
        shape: ProjShape::Value(v),
    } = expr
    else {
        return None;
    };
    if !matches!(**base, Operand::Topic) {
        return None;
    }
    match v.as_ref() {
        Operand::Piped { expr, commands }
            if matches!(**expr, Operand::Topic)
                && let [Command::Func(call)] = commands.as_slice()
                && matches!(call.name.as_str(), "rec" | "record")
                && !call.args.iter().any(item_holds_projector) =>
        {
            Some(call)
        }
        _ => None,
    }
}

/// Whether a projector stands as a value in an item of a
/// constructor (see [`short_record`]).
fn item_holds_projector(arg: &Arg) -> bool {
    match arg {
        Arg::Expr(e) => shape_holds_projector(e),
        Arg::Lit(v) | Arg::Key(v) => v.holds_projector(),
        Arg::Named { value, .. } => value.holds_projector(),
        Arg::Opt { value: Some(e), .. } => shape_holds_projector(e),
        _ => false,
    }
}

/// Whether a projector stands as a value in a shape, through the
/// constructors that hold it: a list, a table, a record, and the
/// trait brackets around one of them. The forms are those the parser
/// folds a shape's typed items in (`fold_typed`).
fn shape_holds_projector(op: &Operand) -> bool {
    use crate::syntax::ast::TableRow;
    match op {
        Operand::Lit(v) => v.holds_projector(),
        Operand::Typed { inner, .. } => shape_holds_projector(inner),
        Operand::List(items) => items.iter().any(shape_holds_projector),
        Operand::Table { rows, .. } => rows.iter().any(|row| match row {
            TableRow::List(items) => items.iter().any(shape_holds_projector),
            TableRow::Record(items) => items.iter().any(|(_, o)| shape_holds_projector(o)),
        }),
        Operand::Piped { expr, commands } if matches!(**expr, Operand::Topic | Operand::Seed) => {
            commands.iter().any(|command| match command {
                Command::Func(call) => call.args.iter().any(item_holds_projector),
                _ => false,
            })
        }
        _ => false,
    }
}

/// [`expr_command`] with the ordinal its scopes stand at: `None` for
/// each thread's place in the context, `Some(g)` for a reducing
/// command's seed, which stands for the group `g` (`@| ($THREAD)`).
#[allow(clippy::too_many_arguments)]
fn expr_command_at<H: Host>(
    expr: &Operand,
    value_mode: bool,
    group: Option<usize>,
    caps: Vec<Thread<H::Ext>>,
    // the context the one thread of `caps` stands for, where the
    // expression is read over it as a whole (`@| (expr)`)
    whole: Option<&[Thread<H::Ext>]>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    caps.into_iter()
        .enumerate()
        .flat_map(|(i, mut c)| {
            // A bare projection over a null topic in value mode reads
            // nothing: the read of a missing thing is null (spec:
            // Projectors, "a read on a null topic later in a pipeline
            // is null"), so `| :.r | ::path` and `map(::path)` over an
            // absent route answer null, not a property of the node the
            // thread stands at. The mode is the parser's, static: after
            // a push the thread is in navigation mode with its topic
            // kept (draft 154), and `| .:r | [:.r = null] | ::name`
            // reads the node whatever was pushed. Any other topic
            // leaves `::key` the position's property, as the colon
            // ladder has it, and an expression around the projection
            // (`?? ::b`) still reads the node.
            if value_mode && matches!(c.topic, Some(Value::Null)) && bare_projection(expr) {
                return vec![c];
            }
            let scope = c.scope_at(group.unwrap_or(i + 1), peers, outer);
            // (a reducing command's expression: the group's ordinal
            // and the number of groups)
            let scope = match group {
                Some(_) => scope.of_group(),
                None => scope,
            };
            let scope = match whole {
                Some(members) => scope.whole_of(members),
                None => scope,
            };
            // The short record item on a thread that stands on a node
            // and holds no value (`/books/* | %(::title; ::year)`):
            // the record is built with a provenance per field, as
            // the keyed constructor's is (`%(t = ::title)`). Until
            // 0.78 the projector built those and dropped them, so
            // the row most reports write had no origins once piped
            // on, and one short item took the keyed fields' with it
            // (lang's finding S7 of 2026-12-04; spec: Provenance of
            // a Value, a record keeps one part per field).
            if whole.is_none()
                && !c.has_members(outer)
                && scope.topic.is_none()
                && let Some(call) = short_record(expr)
                && crate::pipeline::with_run(|s| s.enclosing_topic.last().is_none())
                && host.node_form(&c.ext).is_none()
            {
                let at_node = Scope {
                    topic: None,
                    prov: None,
                    members: &[],
                    ..scope
                };
                match crate::pipeline::operand::record_build(
                    &call.args, host, &c.ext, trace, at_node,
                ) {
                    // (a projector an item evaluated to, which no
                    // look at the shape foresees, is read by the
                    // projection operator's own evaluation below)
                    Ok((record, _)) if record.iter().any(|(_, v)| v.holds_projector()) => {}
                    Ok((record, provs)) => {
                        let (_, prov) = split_fields(
                            record
                                .iter()
                                .cloned()
                                .zip(provs)
                                .map(|((k, v), p)| (k, v, p))
                                .collect(),
                        );
                        c.topic = Some(Value::Record(record));
                        c.prov = prov;
                        return vec![c];
                    }
                    Err(why) => {
                        crate::pipeline::record_refusal(why);
                        c.topic = Some(Value::Null);
                        c.prov = Prov::default();
                        return vec![c];
                    }
                }
            }
            // An index of the topic, a list that keeps a part per
            // item (`@| @ | $_[..2]`, `| $_[1]`, `| $_[::n > 1]`):
            // the items it keeps keep their own provenance, parts
            // and all, and the answer has no other item's origins
            // (spec: Provenance of a Value, "a list keeps one part
            // per item"). Until 0.78 the answer had the whole
            // list's origins and no parts (lang's finding S8 of
            // 2026-12-04, its item half).
            if whole.is_none()
                && !c.has_members(outer)
                && let Operand::Index {
                    base,
                    rows,
                    cols: None,
                } = expr
                && matches!(**base, Operand::Topic)
                && let Some(n) = match &c.topic {
                    Some(Value::List(items)) => Some(items.len()),
                    // (a table's rows, one a part: a row kept by a
                    // condition keeps its own provenance; the user's
                    // ruling of 2026-11-28, lang's finding P2)
                    Some(Value::Table(t)) if c.prov.parts.is_list() => Some(t.n_rows()),
                    _ => None,
                }
                && n > 0
                && c.prov.parts.len() == n
            {
                use crate::pipeline::run::KeptItems;
                let by = rows as *const IndexSpec as usize;
                crate::pipeline::with_run(|s| s.kept_items = None);
                let unlisted = Scope {
                    prov: None,
                    ..scope
                };
                let (mut values, o) = capture(|| eval_operand(host, &c.ext, expr, trace, unlisted));
                let kept = crate::pipeline::with_run(|s| s.kept_items.take())
                    .filter(|(asked, _)| *asked == by)
                    .map(|(_, kept)| kept);
                // (an index answers one value; the operand is
                // evaluated once, here)
                {
                    let value = values.pop().unwrap_or(Value::Null);
                    let prov = match (&value, kept) {
                        (_, Some(KeptItems::One(at))) if at < n => Some(c.prov.item(at)),
                        (Value::List(out), Some(KeptItems::Several(places)))
                            if out.len() == places.len() && places.iter().all(|at| *at < n) =>
                        {
                            Some(Prov::list(
                                places.iter().map(|at| c.prov.item(*at)).collect(),
                            ))
                        }
                        (Value::Table(out), Some(KeptItems::Several(places)))
                            if out.n_rows() == places.len() && places.iter().all(|at| *at < n) =>
                        {
                            Some(c.prov.picked(&places))
                        }
                        // (an index that noted no places: what a
                        // read of the held value answers for it, a
                        // table's row by its ordinal among them)
                        _ => crate::pipeline::operand::held_prov(expr, &scope),
                    };
                    let mut prov = prov.unwrap_or_else(|| c.prov.flat());
                    // (what the brackets' own expression read)
                    prov.origins.union(&o);
                    c.topic = Some(value);
                    c.prov = prov;
                    return vec![c];
                }
            }
            // An operand that yields several values is a step in
            // value position: each value is its own row, as each
            // target of a navigation is.
            if !c.has_members(outer) {
                let before = crate::pipeline::with_run(|s| s.built.take());
                let (mut values, o) = capture(|| eval_operand(host, &c.ext, expr, trace, scope));
                let built = crate::pipeline::with_run(|s| std::mem::replace(&mut s.built, before));
                // a range of no values is no rows, not one null row
                let empty_range = values.is_empty() && matches!(expr, Operand::Range { .. });
                if values.len() > 1 || empty_range {
                    return values
                        .into_iter()
                        .map(|v| {
                            let mut k = c.clone();
                            k.topic = Some(v);
                            k.prov = Prov::leaf(o.clone());
                            k
                        })
                        .collect::<Vec<_>>();
                }
                // an operator at the head of the command (`| + 2`,
                // `| > 10`) reads the topic as a command does: on a
                // thread standing on a node with nothing projected it
                // read null (NOT_A_VALUE), a comparison answering false
                if unprojected(&c, host) && topic_headed(expr) {
                    use crate::value::ambient::Unread;
                    let answer = match values.last() {
                        None | Some(Value::Null) => Some(Unread::Null),
                        Some(Value::Bool(false)) => Some(Unread::False),
                        _ => None,
                    };
                    if let Some(answer) = answer {
                        // the command as it is written after its pipe: a
                        // condition without the parentheses it prints in
                        let written = || {
                            let text =
                                crate::syntax::unparse::command(&Command::Expr(expr.clone()));
                            let text = text.strip_prefix("| ").unwrap_or(&text);
                            match expr {
                                Operand::Group(_) => text
                                    .strip_prefix('(')
                                    .and_then(|t| t.strip_suffix(')'))
                                    .unwrap_or(text),
                                _ => text,
                            }
                            .to_string()
                        };
                        crate::value::ambient::record_unprojected(
                            &written(),
                            "|",
                            answer,
                            written,
                            || node_path(&c, host),
                        );
                    }
                }
                // One value, or none: the thread's topic. The operand
                // is evaluated once: it ran a second time for its one
                // value (`group_value` on a thread with no members is
                // the first value of the same evaluation), twice the
                // work for every expression command and a warning
                // raised in it counted twice.
                let prov = tree_of(expr, &scope, built, o);
                c.topic = Some(values.pop().unwrap_or(Value::Null));
                c.prov = prov;
                return vec![c];
            }
            let before = crate::pipeline::with_run(|s| s.built.take());
            let (value, o) = capture(|| group_value(host, &c.ext, expr, trace, scope));
            let built = crate::pipeline::with_run(|s| std::mem::replace(&mut s.built, before));
            let prov = tree_of(expr, &scope, built, o);
            c.topic = Some(value);
            c.prov = prov;
            vec![c]
        })
        .collect()
}

/// Whether the thread stands on a node with nothing projected: no
/// topic, and a position (a reduction's thread and the calculator's
/// have none).
fn unprojected<H: Host>(c: &Thread<H::Ext>, host: &H) -> bool {
    c.topic.is_none() && host.placed(&c.ext)
}

/// NOT_A_VALUE for a reducer of values that heads a body fed its
/// context as a whole, a record's field, a list's item or a push's
/// body after the aggregation pipe, `@| %(n = sum)`, `@| @(sum;
/// count)`, `@| .s(sum)`: the members that stand on a node with
/// nothing projected are read as null, and the run says so under
/// the reducer's own name, as it does of `@| sum` (spec: the
/// aggregation pipe, "a command after the aggregation pipe that
/// reads the topics of the context", which holds wherever after the
/// pipe the command stands). Any other first command is told
/// nothing here.
pub(crate) fn tell_reduced_members<H: Host>(
    first: Option<&Command>,
    members: &[Thread<H::Ext>],
    host: &H,
) {
    let Some(Command::Func(call) | Command::Agg(call)) = first else {
        return;
    };
    if !reduces_the_context(&call.name) {
        return;
    }
    for member in members.iter().filter(|m| unprojected(m, host)) {
        crate::value::ambient::record_unprojected(
            &call.name,
            "@|",
            crate::value::ambient::Unread::ReadNull,
            || crate::syntax::unparse::fn_call_text(call),
            || node_path(member, host),
        );
    }
}

/// NOT_A_VALUE for a command of the context that reads each
/// thread's topic (`@| zscore`, `@| rank`, `@| timeline`): the threads
/// that stand on a node with nothing projected are told, once for the
/// command.
fn tell_unprojected<H: Host>(
    call: &FnCall,
    caps: &[Thread<H::Ext>],
    host: &H,
    unread: crate::value::ambient::Unread,
) {
    for c in caps.iter().filter(|c| unprojected(c, host)) {
        crate::value::ambient::record_unprojected(
            &call.name,
            "@|",
            unread,
            || crate::syntax::unparse::fn_call_text(call),
            || node_path(c, host),
        );
    }
}

/// The path of the node a thread stands on, for a warning.
fn node_path<H: Host>(c: &Thread<H::Ext>, host: &H) -> String {
    match host.project(&c.ext, &Projection::CoreMeta("name-path".into())) {
        Value::Null => "a node".to_string(),
        path => path.to_string(),
    }
}

/// Whether the command reads its topic as a value: a command of the
/// registry that answers from a value and has no answer of its own to
/// a null topic. The commands that read the thread's position, the
/// ones that take null on purpose (`default`, `type`, the
/// serializers), `rnd` (it reads no topic) and a library's or an
/// environment's command are no part of it.
fn reads_a_value(name: &str) -> bool {
    use crate::syntax::registry::{Layer, OnNull};
    name != "rnd"
        && crate::syntax::registry::spec(name)
            .is_some_and(|s| s.layer == Layer::Value && s.null != OnNull::Keep)
}

/// Whether the command reduces values: a reducer or an association
/// whose inventory row takes a list of numbers, of values or of
/// truth values in one of its signatures (`sum`, `mean`, `join`,
/// `all`, and `describe`, whose first signature is the table's), and
/// the reducers of a list of anything that read each thread's topic
/// (the n-grams, `nulls`). The reducers that take threads as they
/// are, nodes among them (`count`, `first`, `sort`, `unique`), are no
/// part of it.
///
/// (The first signature alone was asked, and the reducers of a list
/// of anything were all taken for keepers of threads: over nodes
/// with nothing projected `@| describe` answered `count = 0` and
/// nulls, `@| bigrams` pairs of nulls and `@| nulls` the number of
/// the threads, with no word, where `@| sum` is told NOT_A_VALUE.
/// The review of 2026-12-17, fix F29.)
fn reduces_values(name: &str) -> bool {
    use crate::syntax::registry::Agg;
    if matches!(name, "bigrams" | "trigrams" | "skipgrams" | "nulls") {
        return true;
    }
    matches!(
        crate::syntax::registry::spec(name).and_then(|s| s.agg),
        Some(Agg::Reducing | Agg::Association { .. })
    ) && crate::syntax::man::row(name).is_some_and(|e| {
        e.typed.split(';').any(|signature| {
            ["list(number)", "list(value)", "list(bool)", "list(int)"]
                .iter()
                .any(|takes| signature.trim_start().starts_with(takes))
        })
    })
}

/// [`reduces_values`] after the aggregation pipe, where `ngrams(n)`
/// reads the topics of the context as `bigrams` and `trigrams` do:
/// `@| trigrams` over nodes with nothing projected was told and
/// `@| ngrams(3)` answered the same nulls with no word. (After the
/// plain pipe `ngrams` reads its own thread's topic and is told by
/// that route, in the words it has there.)
fn reduces_the_context(name: &str) -> bool {
    reduces_values(name) || name == "ngrams"
}

/// Whether the command is a reshape that gathers the topics of the
/// context after the aggregation pipe (spec: Tables and Reshapes,
/// "`@| @` gathers the context: it answers the list of the topics"):
/// over nodes with nothing projected it gathers nulls.
fn gathers_topics(name: &str) -> bool {
    matches!(
        name,
        "@" | "rows" | "flatten" | "row-to-header" | "header-to-row"
    )
}

/// Whether a command's expression is headed by the topic: an arithmetic,
/// a concatenation or a comparison whose first operand is the topic,
/// as an operator at the head of a command reads it (`| + 2`, `| > 10`).
fn topic_headed(expr: &Operand) -> bool {
    fn pred(p: &PredExpr) -> bool {
        match p {
            PredExpr::Compare(left, _, _, _) => operand(left),
            PredExpr::Chain(operands, _, _) => operands.first().is_some_and(operand),
            PredExpr::And(first, _) | PredExpr::Or(first, _) => pred(first),
            _ => false,
        }
    }
    fn operand(o: &Operand) -> bool {
        matches!(o, Operand::Topic) || topic_headed(o)
    }
    match expr {
        Operand::Arith { left, .. } | Operand::Concat { left, .. } => operand(left),
        Operand::Group(p) => pred(p),
        Operand::Cond { cond, .. } => pred(cond),
        _ => false,
    }
}

/// A projection standing alone at the cursor: `:k`, `::k`, `:::k`,
/// no steps before it.
fn bare_projection(expr: &Operand) -> bool {
    matches!(
        expr,
        Operand::Rel {
            steps,
            projection: Some(_),
            anchor: Anchor::Current,
        } if steps.is_empty()
    )
}

/// The first column or field that a `--to` of `call` names and
/// `topic` has not, as the command's refusal.
fn part_lacking(call: &FnCall, topic: Option<&Value>) -> Option<String> {
    use crate::syntax::ast::Operand;
    let names: Vec<&str> = call
        .args
        .iter()
        .filter_map(|a| match a {
            Arg::Opt {
                name,
                value: Some(v),
            } if name == "--to" => Some(v),
            _ => None,
        })
        .flat_map(|v| match v {
            Operand::List(items) => items.iter().collect::<Vec<_>>(),
            one => vec![one],
        })
        .filter_map(|o| match o {
            Operand::Field { base, name, .. } if matches!(**base, Operand::Topic) => {
                Some(name.as_str())
            }
            _ => None,
        })
        .collect();
    match topic? {
        Value::Table(t) => {
            let header = t.header.as_ref()?;
            let missing = names.iter().find(|n| !header.iter().any(|c| c == *n))?;
            Some(format!(
                "{}: no column '{missing}' (the header: {})",
                call.name,
                header.join(", ")
            ))
        }
        Value::Record(fields) => {
            let keys: Vec<&str> = fields.iter().map(|(k, _)| k.as_str()).collect();
            let missing = names.iter().find(|n| !keys.contains(n))?;
            Some(format!(
                "{}: no field '{missing}' (the fields: {})",
                call.name,
                keys.join(", ")
            ))
        }
        // a list has no column to name: refused here under the
        // command written, as the two above are. It went on to
        // `map`, whose refusal named `map`, a command nobody wrote:
        // `= @(1; 2) | unit(min; --to=:z)` was "map: --to names
        // columns, and a list has items". (The review of 2026-12-17,
        // commands-stdlib B10.)
        Value::List(_) if !names.is_empty() => Some(format!(
            "{}: --to names columns, and a list has items: --to=[rows]",
            call.name
        )),
        _ => None,
    }
}

/// A command written with the part it applies to, `cmd(operands;
/// --to=target)`, as the `map` it stands for: `map(cmd(operands);
/// --to=target)`.
fn targeted_as_map(call: &FnCall) -> FnCall {
    use crate::syntax::ast::Operand;
    let (to, own): (Vec<Arg>, Vec<Arg>) = call
        .args
        .iter()
        .cloned()
        .partition(|a| matches!(a, Arg::Opt { name, .. } if name == "--to"));
    let body = Operand::Piped {
        expr: Box::new(Operand::Seed),
        commands: vec![Command::Func(FnCall {
            headless: false,
            name: call.name.clone(),
            args: own,
        })],
    };
    let mut args = vec![Arg::Expr(body)];
    args.extend(to);
    FnCall {
        headless: false,
        name: "map".into(),
        args,
    }
}

/// Whether a `map` body reads the cell it is applied to: a command
/// (`upper`, `round(3)`), an operator-first form (`+ 3`, `?? 0`,
/// which stands on the cell), a held quarq, or an expression that
/// writes the topic out, `$_`. A body that computes from the row
/// (`(:Age > 35)`: under `map` a bare `:name` is the row's cell) or
/// from nothing of the structure (`7`, `$.k`) reads none, and so may
/// write a part that is not there (ruling 2026-11-24: "map shoud
/// refuse reading inexistant fields/columns, but writing is fine.
/// 2. Same for records.").
fn map_body_reads_its_cell(commands: &[Command]) -> bool {
    use crate::syntax::ast::Operand;
    struct Reads(bool);
    impl visit::Visitor for Reads {
        fn operand(&mut self, o: &Operand) {
            match o {
                Operand::Topic | Operand::Cursor | Operand::Seed => self.0 = true,
                Operand::Field {
                    base, bare: true, ..
                } if matches!(**base, Operand::Topic) => {}
                _ => visit::walk_operand(self, o),
            }
        }
    }
    match commands {
        [Command::Expr(Operand::Lit(Value::Quarq(_)))] => true,
        [Command::Expr(e)] => {
            let mut reads = Reads(false);
            visit::Visitor::operand(&mut reads, e);
            reads.0
        }
        _ => true,
    }
}

/// `map(command; --to=:col)` — the element-wise map: the command,
/// read as if a pipe preceded it, applied to every value one level
/// deep — the cells of a table, the items of a list, the fields of a
/// record, each the topic in turn — and the structure answered with
/// the results in place; a table re-types its columns. On a scalar
/// the command on that value. A cell that is a structure reaches the
/// command as one value.
pub(crate) fn map_cells_command<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    use crate::syntax::ast::Operand;
    let Some(body) = call.args.iter().find_map(|a| match a {
        Arg::Expr(e) => Some(e),
        _ => None,
    }) else {
        return refuse_all::<H>(
            caps,
            "map takes a command: map(round(3)), map(?? 0), map(+ 3)",
        );
    };
    // `map(<int>; --to=:D)` — a trait as the body redeclares the
    // columns or fields (spec: The Table, "Mapping over the cells",
    // draft 166): `<int>` declares and casts, `<*>` undeclares
    let redeclare: Option<crate::Typing> = match body {
        Operand::Typed { inner, typing } if matches!(**inner, Operand::Topic) => {
            Some(typing.clone())
        }
        _ => None,
    };
    let commands: Vec<Command> = match body {
        Operand::Piped { expr, commands } if matches!(**expr, Operand::Seed) => commands.clone(),
        other => vec![Command::Expr(other.clone())],
    };
    let reads_its_cell = map_body_reads_its_cell(&commands);
    // `map(q(+ 3))` is `map(+ 3)`: a quarq written in place applies
    // to each cell, a projector it spells is read on it (spec:
    // Quarqs); a bare register (`map($.f)`) is its value, as
    // anywhere a value stands — `map(&$.f)` splices the held quarq
    let held_ref: Option<&Operand> = match commands.as_slice() {
        [Command::Expr(op @ Operand::Lit(Value::Quarq(_)))] => Some(op),
        _ => None,
    };
    // `--to=:col` / `--to=(:a; :b)`: the columns (or fields) mapped;
    // `--to=[rows]` / `--to=[rows]:col`: the cells the value index
    // names (spec: Indexing a Value)
    enum To<'a> {
        Columns(Vec<String>),
        Index {
            rows: &'a IndexSpec,
            cols: Option<&'a IndexSpec>,
            column: Option<&'a str>,
        },
        /// `--to=:::index`: the labels are the mapped part (draft 166)
        Labels,
        /// `--to=:::keys`: the header's names (a record's keys) are
        /// the mapped part — renaming by a command (ruling
        /// 2026-11-05: `map(lower; --to=:::keys)`)
        Keys,
    }
    const TO_FORMS: &str =
        "--to takes the cells to map: --to=:col, --to=(:a; :b), --to=[rows], --to=[rows]:col";
    // `--to` repeated: the columns gathered in the order written
    // (ruling 2026-11-06); the other forms stand alone
    let tos: Vec<Option<&Operand>> = call
        .args
        .iter()
        .filter_map(|a| match a {
            Arg::Opt { name, value } if name == "--to" => Some(value.as_ref()),
            _ => None,
        })
        .collect();
    let gathered: Option<Operand> = (tos.len() > 1).then(|| {
        Operand::List(
            tos.iter()
                .flat_map(|v| match v {
                    Some(Operand::List(items)) => items.clone(),
                    Some(o) => vec![(*o).clone()],
                    None => Vec::new(),
                })
                .collect(),
        )
    });
    let first_to: Option<Option<&Operand>> = match (&gathered, tos.first()) {
        (Some(g), _) => Some(Some(g)),
        (None, Some(v)) => Some(*v),
        (None, None) => None,
    };
    // (which of the columns `--to=` names it wrote with the list
    // sigil, `--to=:@tags`, by name: the option names a column by
    // the column's projector, and the two spellings are held to the
    // column's kind as its reads are)
    let to_lists: Vec<String> = {
        let sigiled = |o: &Operand| match o {
            Operand::ValueMeta { base, key } if matches!(**base, Operand::Topic) => {
                crate::syntax::ast::list_read_key(key).map(str::to_string)
            }
            _ => None,
        };
        match first_to {
            Some(Some(Operand::List(items))) => items.iter().filter_map(sigiled).collect(),
            Some(Some(one)) => sigiled(one).into_iter().collect(),
            _ => Vec::new(),
        }
    };
    let to: Option<To<'_>> = match first_to {
        None => None,
        Some(Some(v)) => {
            let name_of = |o: &Operand| match o {
                Operand::Field { base, name, .. } if matches!(**base, Operand::Topic) => {
                    Some(name.clone())
                }
                // a list column by its projector, `--to=:@tags`
                Operand::ValueMeta { base, key } if matches!(**base, Operand::Topic) => {
                    crate::syntax::ast::list_read_key(key).map(str::to_string)
                }
                _ => None,
            };
            match v {
                Operand::ValueMeta { .. } if name_of(v).is_some() => {
                    Some(To::Columns(vec![name_of(v).expect("checked")]))
                }
                Operand::Rel {
                    steps,
                    projection: Some(Projection::AdapterMeta(k)),
                    anchor: Anchor::Current,
                } if steps.is_empty() && k == "index" => Some(To::Labels),
                Operand::Rel {
                    steps,
                    projection: Some(Projection::AdapterMeta(k)),
                    anchor: Anchor::Current,
                } if steps.is_empty() && k == "keys" => Some(To::Keys),
                Operand::Index { base, rows, cols } if matches!(**base, Operand::Topic) => {
                    Some(To::Index {
                        rows,
                        cols: cols.as_ref(),
                        column: None,
                    })
                }
                Operand::Field { base, name, .. } => match &**base {
                    Operand::Index { base, rows, cols } if matches!(**base, Operand::Topic) => {
                        Some(To::Index {
                            rows,
                            cols: cols.as_ref(),
                            column: Some(name.as_str()),
                        })
                    }
                    Operand::Topic => Some(To::Columns(vec![name.clone()])),
                    _ => return refuse_all::<H>(caps, TO_FORMS),
                },
                Operand::List(items) => match items.iter().map(name_of).collect::<Option<Vec<_>>>()
                {
                    // (a part named twice is that part: the first
                    // of each name is kept. `--to=(:x; :x)` wrote a
                    // new column, and a new field, twice, a header
                    // that names `x` two times, where the header
                    // rule holds "wherever a header is made". An
                    // existing column written twice was mapped once
                    // already. The review of 2026-12-17,
                    // commands-stdlib B9.)
                    Some(names) => {
                        let mut once: Vec<String> = Vec::with_capacity(names.len());
                        for name in names {
                            if !once.contains(&name) {
                                once.push(name);
                            }
                        }
                        Some(To::Columns(once))
                    }
                    None => return refuse_all::<H>(caps, TO_FORMS),
                },
                _ => return refuse_all::<H>(caps, TO_FORMS),
            }
        }
        Some(None) => return refuse_all::<H>(caps, TO_FORMS),
    };
    if redeclare.is_some() && matches!(to, Some(To::Index { .. } | To::Keys)) {
        return refuse_all::<H>(
            caps,
            "map: --to under a trait names columns or fields, not rows or the header: rows have no type, nor does the header",
        );
    }
    caps.into_iter()
        .enumerate()
        .map(|(i, mut c)| {
            // on a node `map` is refused: a node is no structure of cells
            if c.topic.is_none() {
                record_refusal("map applies to the cells of a structure, and a node is none: read a value first (| %, | @, ::prop)".into());
                c.topic = Some(Value::Null);
                return c;
            }
            let topic = c.topic.take().unwrap_or(Value::Null);
            let scope = c.scope_at(i + 1, peers, outer);
            // `--to=:tags` on a list column, `--to=:@year` on a
            // column of single values: refused, each naming the
            // other spelling (spec: The Table, "List columns"; lang's
            // reading of 2026-12-09, one rule for every place a
            // projector names a column). A record's field that holds
            // a list is named under either, as it is read.
            if let Some(To::Columns(names)) = &to {
                let wrong = names.iter().find_map(|name| {
                    let list = to_lists.contains(name);
                    let kind = match &topic {
                        Value::Table(t) => t.column_position(name).and_then(|j| t.list_column(j)),
                        Value::Record(fields) => match fields.get(name) {
                            Some(Value::List(_)) if list => Some(true),
                            Some(Value::List(_) | Value::Null) | None => None,
                            Some(_) => Some(false),
                        },
                        _ => None,
                    };
                    match (kind, list) {
                        (Some(false), true) if matches!(topic, Value::Record(_)) => {
                            let n = crate::syntax::unparse::name_text(name);
                            let l = crate::syntax::unparse::list_name_text(name);
                            Some(format!(
                                "map: '--to=:@{l}' names a list, and the field '{name}' holds a \
                                 single value: it is written '--to=:{n}'"
                            ))
                        }
                        // (a column's two refusals are every
                        // command's: one sentence)
                        _ => stdlib::named_column_kind_at("--to=", name, list, kind)
                            .map(|why| format!("map: {why}")),
                    }
                });
                if let Some(why) = wrong {
                    record_refusal(why);
                    c.topic = Some(Value::Null);
                    return c;
                }
            }
            if let Some(typing) = &redeclare {
                let redeclared: Result<Value, String> = match &topic {
                    Value::Table(t) => {
                        let on: Vec<bool> = match &to {
                            // the data columns; the index is touched
                            // through `--to=:::index` alone
                            None => (0..t.width()).map(|j| j >= t.index).collect(),
                            Some(To::Labels) => {
                                if t.index == 0 {
                                    Err("--to=:::index names the labels, and the table has no index".to_string())
                                } else {
                                    Ok((0..t.width()).map(|j| j < t.index).collect())
                                }
                            }
                            .unwrap_or_default(),
                            Some(To::Columns(names)) => match &t.header {
                                Some(h) => {
                                    if let Some(missing) = names.iter().find(|n| !h.contains(n)) {
                                        Err(format!("no column '{missing}' (the header: {})", h.join(", ")))
                                    } else {
                                        Ok(h.iter().map(|k| names.contains(k)).collect())
                                    }
                                }
                                None => Err("--to names columns, and the table has no header".into()),
                            }
                            .unwrap_or_default(),
                            Some(To::Index { .. } | To::Keys) => unreachable!("refused above"),
                        };
                        if on.len() != t.width() {
                            Err(match (&to, &t.header) {
                                (Some(To::Labels), _) => "--to=:::index names the labels, and the table has no index".to_string(),
                                (Some(To::Columns(names)), Some(h)) => {
                                    let missing = names.iter().find(|n| !h.contains(n)).cloned().unwrap_or_default();
                                    format!("no column '{missing}' (the header: {})", h.join(", "))
                                }
                                _ => "--to names columns, and the table has no header".to_string(),
                            })
                        } else {
                            let mut declared: Vec<Option<crate::ColumnType>> =
                                (0..t.width()).map(|j| t.declaration(j)).collect();
                            // (a list column named with its sigil,
                            // `map(<float>; --to=:@marks)`, is declared
                            // by its items' type, as its projector
                            // declares it, `:@marks<float>`)
                            for (j, on) in on.iter().enumerate() {
                                if *on {
                                    declared[j] = match to_lists.contains(&t.column_name(j)) {
                                        true => typing
                                            .declared()
                                            .map(|item| crate::ColumnType::List(std::sync::Arc::new(item))),
                                        false => typing.declared(),
                                    };
                                }
                            }
                            crate::Table::typed(t.header.clone(), t.rows_vec(), declared).map(|nt| Value::table(nt.with_levels(t.levels)))
                        }
                    }
                    // on a record the fields named are cast into the
                    // declaration (the declaration itself is kept
                    // from draft 166's record, to come)
                    Value::Record(fields) => {
                        let on: Vec<bool> = match &to {
                            None => vec![true; fields.len()],
                            Some(To::Columns(names)) => fields.iter().map(|(k, _)| names.contains(k)).collect(),
                            Some(To::Labels) => vec![false; fields.len()],
                            Some(To::Index { .. } | To::Keys) => unreachable!("refused above"),
                        };
                        // the fields named are cast and DECLARED, as a
                        // table's columns are (finding 2026-11-06: the key
                        // was left undeclared); `<*>` undeclares them; the
                        // other fields keep their declarations and keys
                        let mut rec = fields.clone();
                        let mut err = None;
                        for (i, ((k, v), on)) in fields.iter().zip(on).enumerate() {
                            if !on {
                                continue;
                            }
                            match typing.declared() {
                                Some(ty) => match crate::value::cast_cell(v, &ty) {
                                    Some(x) => {
                                        rec.set_value(i, x);
                                        rec.declare(i, Some(ty));
                                    }
                                    None => {
                                        err = Some(format!(
                                            "field '{k}' is declared {}, and holds {}, which does not cast to it",
                                            ty.word(),
                                            crate::value::held_text(v)
                                        ));
                                        break;
                                    }
                                },
                                None => rec.declare(i, None),
                            }
                        }
                        match err {
                            Some(e) => Err(e),
                            None => Ok(Value::Record(rec)),
                        }
                    }
                    other => Err(format!(
                        "a trait as the body redeclares a table's columns or a record's fields, not {}",
                        stdlib::kind_of(other)
                    )),
                };
                c.topic = Some(match redeclared {
                    Ok(v) => v,
                    Err(why) => {
                        record_refusal(format!("map({}): {why}", typing.spelling()));
                        Value::Null
                    }
                });
                return c;
            }
            let held = held_ref.map(|op| operand_scalar(host, &c.ext, op, trace, scope));
            let in_structure = matches!(
                topic,
                Value::Table(_) | Value::List(_) | Value::Record(_)
            );
            // the body on one cell; over a table the row stands in
            // reach of the body's bare `:name` reads (ruling
            // 2026-11-05), the cell its topic; a body that spreads
            // (`map(split(","))`) answers its values as a list
            let apply = |cell: &Value, row: Option<Value>| -> Value {
                let run = || -> Value {
                    let body = match &held {
                        Some(Value::Quarq(q)) => (*q.body).clone(),
                        Some(p) if p.holds_projector() => {
                            let cscope = Scope {
                                topic: Some(cell),
                                prov: None,
                                members: &[],
                                ..scope
                            };
                            let read = |l: u8, k: &str| {
                                crate::pipeline::operand::read_projection(host, &c.ext, l, k, trace, cscope)
                            };
                            return crate::pipeline::operand::walk_projections(p.clone(), &read);
                        }
                        _ => commands.clone(),
                    };
                    let piped = Operand::Piped {
                        expr: Box::new(Operand::Lit(cell.clone())),
                        commands: body,
                    };
                    // the body's commands stand on a cell of a
                    // structure, or on the lone value `map` was given:
                    // a numeric command leaves a cell of a kind it
                    // does not take, and answers null for a lone value
                    // (ruling 2026-11-10), as on the plain pipe
                    crate::value::ambient::mark_cells(in_structure);
                    let mut values =
                        crate::pipeline::operand::eval_operand(host, &c.ext, &piped, trace, scope);
                    crate::value::ambient::mark_cells(false);
                    match values.len() {
                        0 => Value::Null,
                        1 => values.pop().expect("one"),
                        _ => Value::list(values),
                    }
                };
                match row {
                    Some(r) => with_row_in_reach(r, run),
                    None => run(),
                }
            };
            // the cells the index form names, read on this topic
            let mask = match &to {
                Some(To::Index { rows, cols, column }) => {
                    let resolve = |s: &IndexSpec| {
                        crate::pipeline::operand::resolve_index_spec(host, &c.ext, s, trace, scope)
                    };
                    let resolved = (|| -> Result<stdlib::IndexMask, String> {
                        let rows = resolve(rows)?;
                        let cols = cols.map(resolve).transpose()?;
                        stdlib::index_mask(&topic, &rows, cols.as_ref(), *column)
                    })();
                    match resolved {
                        Ok(m) => Some(m),
                        Err(why) => {
                            record_refusal(format!("map: {why}"));
                            c.topic = Some(Value::Null);
                            return c;
                        }
                    }
                }
                _ => None,
            };
            // `--to=:::index`: each label the topic in turn; the shape of
            // the results decides the index (spec: The Table, "The
            // index"): a list one TUPLE column named by the levels
            // joined with `_`, a record new levels named by its keys, a
            // scalar one level (renamed under one, joined under several)
            if let (Some(To::Labels), Value::Table(t)) = (&to, &topic) {
                let rebuilt = (|| -> Result<Value, String> {
                    let labels = t
                        .labels()
                        .ok_or_else(|| "--to=:::index names the labels, and the table has no index".to_string())?;
                    let results: Vec<Value> = labels.iter().map(|l| apply(l, None)).collect();
                    let joined = t.level_names().join("_");
                    let data: Vec<usize> = (t.index..t.width()).collect();
                    let body = |r: &Vec<Value>| -> Vec<Value> { data.iter().map(|&j| r.get(j).cloned().unwrap_or(Value::Null)).collect() };
                    let data_header: Vec<String> = data.iter().map(|&j| t.column_name(j)).collect();
                    let data_declared: Vec<Option<crate::ColumnType>> = data.iter().map(|&j| t.declaration(j)).collect();
                    if results.iter().all(|v| matches!(v, Value::List(_))) {
                        let arity = results.iter().map(|v| v.clone().into_items().map_or(0, |i| i.len())).max().unwrap_or(0);
                        // the tuple's types: each position typed as a column
                        let types: Vec<crate::ColumnType> = (0..arity)
                            .map(|p| {
                                let cells: Vec<Value> = results
                                    .iter()
                                    .map(|v| v.clone().into_items().and_then(|i| i.get(p).cloned()).unwrap_or(Value::Null))
                                    .collect();
                                crate::value::type_column(cells).0
                            })
                            .collect();
                        let tuple = crate::ColumnType::Tuple(std::sync::Arc::new(types));
                        let mut header = vec![joined];
                        header.extend(data_header);
                        let mut declared: Vec<Option<crate::ColumnType>> = vec![Some(tuple)];
                        declared.extend(data_declared);
                        let rows: Vec<Vec<Value>> = t
                            .rows()
                            .zip(&results)
                            .map(|(r, l)| {
                                let mut row = vec![l.clone()];
                                row.extend(body(&r.cells()));
                                row
                            })
                            .collect();
                        return crate::Table::typed(Some(header), rows, declared).map(|nt| Value::table(nt.with_index(1).with_levels(t.levels)));
                    }
                    if results.iter().all(|v| matches!(v, Value::Record(_))) {
                        let mut keys: Vec<String> = Vec::new();
                        for v in &results {
                            if let Value::Record(r) = v {
                                for (k, _) in r.iter() {
                                    if !keys.contains(k) {
                                        keys.push(k.clone());
                                    }
                                }
                            }
                        }
                        let mut header = keys.clone();
                        header.extend(data_header);
                        let mut declared: Vec<Option<crate::ColumnType>> = vec![None; keys.len()];
                        declared.extend(data_declared);
                        let rows: Vec<Vec<Value>> = t
                            .rows()
                            .zip(&results)
                            .map(|(r, l)| {
                                let mut row: Vec<Value> = match l {
                                    Value::Record(rec) => keys.iter().map(|k| rec.get(k).cloned().unwrap_or(Value::Null)).collect(),
                                    _ => vec![Value::Null; keys.len()],
                                };
                                row.extend(body(&r.cells()));
                                row
                            })
                            .collect();
                        let n = keys.len();
                        return crate::Table::typed(Some(header), rows, declared).map(|nt| Value::table(nt.with_index(n).with_levels(t.levels)));
                    }
                    if results.iter().any(|v| !crate::stdlib::flat_cell(v)) {
                        return Err("--to=:::index: the labels mapped are all lists, all records or all scalars; the results mix them".into());
                    }
                    let name = if t.index == 1 { t.column_name(0) } else { joined };
                    let mut header = vec![name];
                    header.extend(data_header);
                    let mut declared: Vec<Option<crate::ColumnType>> = vec![if t.index == 1 { t.declaration(0) } else { None }];
                    declared.extend(data_declared);
                    let rows: Vec<Vec<Value>> = t
                        .rows()
                        .zip(&results)
                        .map(|(r, l)| {
                            let mut row = vec![l.clone()];
                            row.extend(body(&r.cells()));
                            row
                        })
                        .collect();
                    crate::Table::typed(Some(header), rows, declared).map(|nt| Value::table(nt.with_index(1).with_levels(t.levels)))
                })();
                c.topic = Some(match rebuilt {
                    Ok(v) => v,
                    Err(why) => {
                        record_refusal(format!("map: {why}"));
                        Value::Null
                    }
                });
                c.prov = c.prov.flat();
                return c;
            }
            // `--to=:::keys` (ruling 2026-11-05): the header's names
            // (a record's keys) each the topic in turn, the results
            // the new names — renaming by a command
            if let Some(To::Keys) = &to {
                let renamed = (|| -> Result<Value, String> {
                    let name_of = |k: &str| -> Result<String, String> {
                        match apply(&Value::Str(k.to_string()), None) {
                            Value::Str(s) => Ok(s),
                            other => Err(format!(
                                "--to=:::keys: the name '{k}' mapped to {}, not text",
                                stdlib::kind_of(&other)
                            )),
                        }
                    };
                    match &topic {
                        Value::Table(t) => {
                            let Some(h) = &t.header else {
                                return Err("--to=:::keys names the header, and the table has none".into());
                            };
                            let names = h.iter().map(|k| name_of(k)).collect::<Result<Vec<_>, _>>()?;
                            crate::Table::typed(Some(names), t.rows_vec(), t.declared.clone())
                                .map(|nt| Value::table(nt.with_index(t.index).with_name(t.name.clone()).with_levels(t.levels)))
                        }
                        Value::Record(f) => {
                            let names = f.iter().map(|(k, _)| name_of(k)).collect::<Result<Vec<_>, _>>()?;
                            let values: Vec<Value> = f.iter().map(|(_, v)| v.clone()).collect();
                            Ok(Value::record(names.into_iter().zip(values).collect()))
                        }
                        other => Err(format!(
                            "--to=:::keys maps the names of a table's columns or a record's fields, not {}",
                            stdlib::kind_of(other)
                        )),
                    }
                })();
                c.topic = Some(match renamed {
                    Ok(v) => v,
                    Err(why) => {
                        record_refusal(format!("map: {why}"));
                        Value::Null
                    }
                });
                c.prov = c.prov.flat();
                return c;
            }
            let mapped = match topic {
                Value::Table(t) => {
                    // `--to=:new` (ruling 2026-11-05): a column the
                    // table lacks is appended last, null down the rows
                    // until the body fills it, typed by its cells.
                    // The body fills it from the row; one that reads
                    // its cell has none to read there and is refused
                    // (ruling 2026-11-24; it mapped a column of nulls)
                    let t = match (&to, &t.header) {
                        (Some(To::Columns(names)), Some(h))
                            if redeclare.is_none() && names.iter().any(|n| !h.contains(n)) =>
                        {
                            if reads_its_cell {
                                let missing = names
                                    .iter()
                                    .find(|n| !h.contains(n))
                                    .expect("a name the header lacks");
                                record_refusal(format!(
                                    "map: no column '{missing}' (the header: {}), and the body \
                                     reads the cell it names; a body that computes from the \
                                     row writes the column, 'map((…); --to=:{missing})'",
                                    h.join(", ")
                                ));
                                c.topic = Some(Value::Null);
                                return c;
                            }
                            let mut header = h.clone();
                            let mut declared = t.declared.clone();
                            declared.resize(t.width(), None);
                            let mut rows = t.rows_vec();
                            for n in names.iter().filter(|n| !h.contains(n)) {
                                header.push(n.clone());
                                declared.push(None);
                                for r in rows.iter_mut() {
                                    r.resize(header.len() - 1, Value::Null);
                                    r.push(Value::Null);
                                }
                            }
                            match crate::Table::typed(Some(header), rows, declared) {
                                Ok(nt) => std::sync::Arc::new(nt.with_index(t.index).with_name(t.name.clone()).with_levels(t.levels)),
                                Err(why) => {
                                    record_refusal(format!("map: {why}"));
                                    c.topic = Some(Value::Null);
                                    return c;
                                }
                            }
                        }
                        _ => t,
                    };
                    let names: Vec<String> = (0..t.width()).map(|j| t.column_name(j)).collect();
                    // a plain `map` maps the data columns and leaves the
                    // index column(s) as they are (spec: the index is
                    // touched through `--to=:::index` alone)
                    let index = t.index;
                    let on_cell: Box<dyn Fn(usize, usize) -> bool> = match (&to, &mask) {
                        (None, _) => Box::new(move |_, j| j >= index),
                        (Some(To::Columns(names)), _) => match &t.header {
                            Some(h) => {
                                if let Some(missing) = names.iter().find(|n| !h.contains(n)) {
                                    record_refusal(format!(
                                        "map: no column '{missing}' (the header: {})",
                                        h.join(", ")
                                    ));
                                    c.topic = Some(Value::Null);
                                    return c;
                                }
                                let on: Vec<bool> = h.iter().map(|k| names.contains(k)).collect();
                                Box::new(move |_, j| on.get(j).copied().unwrap_or(false))
                            }
                            None => {
                                record_refusal(
                                    "map: --to names columns, and the table has no header".into(),
                                );
                                c.topic = Some(Value::Null);
                                return c;
                            }
                        },
                        (Some(To::Index { .. }), Some(stdlib::IndexMask::Cells { rows, cols })) => {
                            let (rows, cols) = (rows.clone(), cols.clone());
                            Box::new(move |i, j| rows.contains(&i) && cols.contains(&j))
                        }
                        _ => Box::new(|_, _| false),
                    };
                    // (the rows a windowed read in the body reads
                    // around)
                    let window = crate::pipeline::run::RowWindow::over(&t);
                    // (and the kinds of its columns, which hold a
                    // cell's read in the body to its spelling)
                    let rows = crate::pipeline::run::with_table_kinds(&t, || {
                        t.rows()
                            .enumerate()
                            .map(|(i, r)| {
                                let row = Value::record(
                                    names.iter().cloned().zip(r.iter()).collect(),
                                );
                                crate::pipeline::run::at_window_row(&window, i, || {
                                    r.iter()
                                        .enumerate()
                                        .map(|(j, cell)| {
                                            if on_cell(i, j) {
                                                apply(&cell, Some(row.clone()))
                                            } else {
                                                cell.clone()
                                            }
                                        })
                                        .collect()
                                })
                            })
                            .collect()
                    });
                    // a declared column casts the results or refuses,
                    // an undeclared one re-types
                    match t.rebuild(rows) {
                        Ok(t) => Value::table(t),
                        Err(why) => {
                            record_refusal(format!("map: {why}"));
                            Value::Null
                        }
                    }
                }
                Value::List(items) => {
                    let on: Vec<bool> = match (&to, &mask) {
                        (None, _) => vec![true; items.len()],
                        (_, Some(stdlib::IndexMask::Positions(p))) => {
                            (0..items.len()).map(|i| p.contains(&i)).collect()
                        }
                        _ => {
                            record_refusal("map: --to names columns, and a list has items: --to=[rows]".into());
                            c.topic = Some(Value::Null);
                            return c;
                        }
                    };
                    Value::list(
                        items
                            .iter()
                            .zip(on)
                            .map(|(v, on)| if on { apply(v, None) } else { v.clone() })
                            .collect(),
                    )
                }
                Value::Record(fields) => {
                    // `--to=:new` on a record, as on a table (ruling
                    // 2026-11-24: "Same for records"): a field the
                    // record lacks is written by a body that computes
                    // it from the record, appended last; a body that
                    // reads its cell is refused. (A name the record
                    // lacked was passed over without a word.)
                    let written: Vec<(String, Value)> = match &to {
                        Some(To::Columns(names)) if redeclare.is_none() => {
                            let lacking: Vec<&String> = names
                                .iter()
                                .filter(|n| !fields.iter().any(|(k, _)| k == *n))
                                .collect();
                            if let (true, Some(missing)) = (reads_its_cell, lacking.first()) {
                                record_refusal(format!(
                                    "map: no field '{missing}' (the fields: {}), and the body \
                                     reads the cell it names; a body that computes from the \
                                     record writes the field, 'map((…); --to=:{missing})'",
                                    fields
                                        .iter()
                                        .map(|(k, _)| k.as_str())
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                ));
                                c.topic = Some(Value::Null);
                                return c;
                            }
                            let whole = Value::Record(fields.clone());
                            lacking
                                .into_iter()
                                .map(|n| (n.clone(), apply(&Value::Null, Some(whole.clone()))))
                                .collect()
                        }
                        _ => Vec::new(),
                    };
                    let on: Vec<bool> = match (&to, &mask) {
                        (None, _) => vec![true; fields.len()],
                        (Some(To::Columns(names)), _) => {
                            fields.iter().map(|(k, _)| names.contains(k)).collect()
                        }
                        (_, Some(stdlib::IndexMask::Positions(p))) => {
                            (0..fields.len()).map(|i| p.contains(&i)).collect()
                        }
                        _ => vec![false; fields.len()],
                    };
                    // a declared field casts the result into its type
                    // or refuses naming the field (draft 166)
                    let mut values = Vec::with_capacity(fields.len());
                    let mut err = None;
                    for (i, ((k, v), on)) in fields.iter().zip(on).enumerate() {
                        let v = if on { apply(v, None) } else { v.clone() };
                        let v = match fields.declaration(i) {
                            Some(ty) if on => match crate::value::cast_cell(&v, &ty) {
                                Some(x) => x,
                                None => {
                                    err = Some(format!(
                                        "map: field '{k}' is declared {}, and the result {} does not cast to it",
                                        ty.word(),
                                        crate::value::held_text(&v)
                                    ));
                                    break;
                                }
                            },
                            _ => v,
                        };
                        values.push(v);
                    }
                    match err {
                        Some(why) => {
                            record_refusal(why);
                            Value::Null
                        }
                        None => {
                            let mut mapped = fields.with_values(values);
                            for (k, v) in written {
                                mapped.push_field(k, v);
                            }
                            Value::Record(mapped)
                        }
                    }
                }
                scalar => apply(&scalar, None),
            };
            c.topic = Some(mapped);
            c.prov = c.prov.flat();
            c
        })
        .collect()
}

/// `| graft(NOTATION)` — grafting on demand (spec: Grafting): each
/// thread's text topic (a node's text where it has none) parses as
/// the notation named, or as it declares itself when none is, and
/// the thread then stands on the parsed document's root in
/// navigation mode, as a push leaves it, its register and origins
/// kept, so a step walks on into what a program or a column handed
/// over as text. A text that does not parse as asked refuses the
/// query; a null topic stays null; a topic that is no text refuses
/// naming its kind.
fn graft_command<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    let mut out = Vec::with_capacity(caps.len());
    for (i, mut c) in caps.into_iter().enumerate() {
        let scope = c.scope_at(i + 1, peers, outer);
        let notation = match call.args.first() {
            None => None,
            Some(Arg::Lit(v) | Arg::Key(v)) => Some(v.to_string()),
            // A reading prefix written bare, `graft(text:markdown)`,
            // `graft(code:rust)`, reads as the words it is, not as
            // the typed operand (`"text":markdown`) or the path the
            // parser took it for; any other expression names the
            // notation by its value (`graft($.fmt)`).
            Some(Arg::Expr(e)) => {
                let written = crate::syntax::unparse::operand_text(e).replace('"', "");
                if is_graft_operand(&written) {
                    Some(written)
                } else {
                    Some(operand_scalar(host, &c.ext, e, trace, scope).to_string())
                }
            }
            Some(_) => {
                record_refusal(
                    "graft takes one operand, the notation's name: graft(json), graft(csv)".into(),
                );
                return Vec::new();
            }
        };
        // the command as written, the site of what it tells
        let written = match &notation {
            Some(n) => format!("graft({n})"),
            None => "graft".to_string(),
        };
        // A thread that stands on a node with no value in hand: the
        // node's own text, read where it lies (spec: Grafting, "a
        // text topic, or the text of the thread's node"). A leaf
        // grafts in place and the thread stays on it. (The command
        // read the node's value, which a file and a member of an
        // archive do not have: `//store.json | graft(json)` answered
        // null.)
        let grafted = match &c.topic {
            None => host.graft_at(&c.ext, notation.as_deref()),
            Some(_) => None,
        };
        let grafted = match grafted {
            Some(done) => done,
            None => {
                let text = match effective_topic(&c, host) {
                    Value::Null => {
                        c.topic = Some(Value::Null);
                        out.push(c);
                        continue;
                    }
                    Value::Str(s) => s,
                    other => {
                        let shown: String = other.to_string().chars().take(40).collect();
                        record_refusal(format!(
                            "graft reads a text; the topic is {} ({shown})",
                            crate::stdlib::functions::type_of(&other)
                        ));
                        return Vec::new();
                    }
                };
                match host.graft(&text, notation.as_deref()) {
                    None => {
                        record_refusal(
                            "graft needs an arbor with a composing layer behind it; this host \
                             has none"
                                .into(),
                        );
                        return Vec::new();
                    }
                    Some(done) => done,
                }
            }
        };
        match grafted {
            // a text that is not written in the notation answers
            // null, as a null topic does, and the run says so in the
            // step's warning (spec: Grafting; it refused the query,
            // so one such cell of a column ended the run)
            Err(crate::GraftRefusal::NotWritten { notation, text }) => {
                crate::value::ambient::record_not_in_notation(&written, &notation, None, &text);
                c.topic = Some(Value::Null);
                out.push(c);
            }
            Err(crate::GraftRefusal::Refused(why)) => {
                record_refusal(why);
                return Vec::new();
            }
            Ok(at) => {
                c.ext = host.restate(&scope, &at);
                c.topic = None;
                c.prov = c.prov.flat();
                out.push(c);
            }
        }
    }
    out
}

/// Whether a written operand is a graft operand's shape: a word, or
/// `word:word` (a reading prefix over a notation), letters, digits,
/// `_`, `-`, `+` and `.` in the words.
fn is_graft_operand(written: &str) -> bool {
    let word = |w: &str| {
        !w.is_empty()
            && w.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && w.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '.'))
    };
    match written.split_once(':') {
        Some((r, n)) => word(r) && (n.is_empty() || word(n)),
        None => word(written),
    }
}

/// Every thread refused with one message, the topic null.
fn refuse_all<H: Host>(caps: Vec<Thread<H::Ext>>, why: &str) -> Vec<Thread<H::Ext>> {
    record_refusal(why.into());
    caps.into_iter()
        .map(|mut c| {
            c.topic = Some(Value::Null);
            c
        })
        .collect()
}

/// `.name(expr)` — push an expression's value. `apply_command`'s arm.
pub(crate) fn expr_push_command<H: Host>(
    name: &Option<String>,
    expr: &Operand,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    caps.into_iter()
        .enumerate()
        .map(|(i, mut c)| {
            let scope = c.scope_at(i + 1, peers, outer);
            // (the value with its tree: a record or a list pushed
            // keeps a part for each field and item)
            let (value, tree) =
                crate::pipeline::operand::operand_tree(host, &c.ext, expr, trace, scope);
            // a pushed quarq records the pushing thread's topic: what
            // `&$.x!!` applies it to (the position rides the site)
            let value = match value {
                Value::Quarq(mut q) => {
                    q.at = c.topic.clone().map(Box::new);
                    Value::Quarq(q)
                }
                v => v,
            };
            c.register.push(Reg {
                prov: tree,
                site: host.origin_at(&c.ext),
                placed: host.placed(&c.ext),
                name: name.clone(),
                value,
            });
            // A push appends to the capsa and leaves the cursor as
            // it is: the topic before the push is the topic after
            // it (spec: Def Capsa, draft 154). The PUSH is still
            // what returns the thread to navigation mode: a
            // following step is legal and rebuilds the threads, the
            // pushed value safe in the register (spec: Execution
            // Modes).
            c
        })
        .collect()
}

/// `.%(...)` — build the record and push it. `apply_command`'s arm.
pub(crate) fn record_push_command<H: Host>(
    name: &Option<String>,
    call: &FnCall,
    enriched: &bool,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    caps.into_iter()
        .enumerate()
        .map(|(i, mut c)| {
            let scope = c.scope_at(i + 1, peers, outer);
            let built = match record_fields_prov(&call.args, host, &c.ext, trace, scope) {
                Ok(f) => f,
                Err(why) => {
                    crate::pipeline::record_refusal(why);
                    return c;
                }
            };
            let (fields, prov) = if *enriched {
                let mut fields = named_register_fields(&c.register);
                let mut parts = named_register_parts(&c.register);
                for (name, value, p) in built {
                    match fields.iter_mut().find(|(n, _)| n == &name) {
                        Some((_, v)) => *v = value,
                        None => fields.push((name.clone(), value)),
                    }
                    match parts.iter_mut().find(|(n, _)| n == &name) {
                        Some((_, q)) => *q = p,
                        None => parts.push((name, p)),
                    }
                }
                (fields, Prov::record(parts))
            } else {
                split_fields(built)
            };
            // Filed, the topic left as it was (spec: the record
            // push, draft 154): `.%(…)` one anonymous regula, beside
            // `.name%(…)` under the name and `.%%(…)` the enriched
            // view (ruling 2026-11-05: the spec stands; `| %(…) | .%`
            // files a constructor's fields).
            c.register.push(Reg {
                prov,
                site: host.origin_at(&c.ext),
                placed: host.placed(&c.ext),
                name: name.clone(),
                value: Value::Record(fields.into()),
            });
            c
        })
        .collect()
}

/// `@| collapse`: one thread per distinct node among the context's
/// threads, in order of first arrival; its `@-` the union of their
/// arriving edges, its capsa the gathering the merge used to make
/// (equal regulae kept once, differing ones gathered as lists);
/// `collapse(-e)` keeps threads apart by arriving edge, so it
/// collapses only what differs by route alone (spec: Expansion
/// paths).
pub(crate) fn collapse_command<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
) -> Vec<Thread<H::Ext>> {
    if let Some(c) = caps.iter().find(|c| c.topic.is_some()) {
        record_refusal(format!(
            "collapse gathers the threads standing on nodes, and the context holds values ({}): \
             collapse before projecting",
            c.topic.as_ref().map_or(Value::Null, stdlib::type_of)
        ));
        return Vec::new();
    }
    let by_edge = call
        .args
        .iter()
        .any(|a| matches!(a, Arg::Opt { name, .. } if name == "-e" || name == "--edges"));
    let mut out: Vec<Thread<H::Ext>> = Vec::new();
    // per kept thread, which of its regulae hold a gathering by now:
    // a regula whose own value is a list is one value like any other
    // (the first thread's list was taken for "the items so far", so
    // `.x(::tags)` collapsed to one flat list with the later lists
    // nested in it, and a list beside a scalar lost the scalar).
    // The items gathered so far are kept here until the end: the
    // regula's list was cloned, scanned and rebuilt at every merge,
    // so n threads on one node cost n squared in copies.
    let mut gathered: Vec<Vec<Option<Vec<Value>>>> = Vec::new();
    let mut index: HashMap<(<H::Ext as Attachment>::Key, Option<String>), usize> = HashMap::new();
    for c in caps {
        let key = (
            host.intrinsic_key(&c.ext),
            if by_edge { c.ext.crossing_key() } else { None },
        );
        match index.get(&key) {
            Some(&i) => {
                let kept = &mut out[i];
                kept.prov.origins.union(&c.prov.origins);
                kept.ext.gather(c.ext);
                // the capsa: equal regulae once, differing ones
                // gathered as a list of the distinct values
                for (j, (a, b)) in kept.register.iter_mut().zip(c.register).enumerate() {
                    a.prov.origins.union(&b.prov.origins);
                    match &mut gathered[i][j] {
                        Some(items) => {
                            if !items.contains(&b.value) {
                                items.push(b.value);
                            }
                        }
                        slot @ None => {
                            if a.value != b.value {
                                *slot = Some(vec![a.value.clone(), b.value]);
                            }
                        }
                    }
                }
            }
            None => {
                index.insert(key, out.len());
                gathered.push(vec![None; c.register.len()]);
                out.push(c);
            }
        }
    }
    // each gathering becomes its regula's value, once
    for (kept, lists) in out.iter_mut().zip(gathered) {
        for (reg, items) in kept.register.iter_mut().zip(lists) {
            if let Some(items) = items {
                reg.value = Value::list(items);
            }
        }
    }
    out
}

/// The order and selection family (`sort_by`, `reverse`, `first`, …):
/// thread-preserving, the effective topic baked in. `apply_command`'s
/// arm.
pub(crate) fn order_command<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
) -> Vec<Thread<H::Ext>> {
    // an order over values from a withheld property would reveal
    // them (spec: omitted data)
    if caps.iter().any(|c| c.prov.origins.omitted) {
        crate::value::ambient::refuse_omitted();
        return Vec::new();
    }
    // `first` / `last` over an empty context: an empty input
    // reduces to null (spec: Aggregate Commands), a thread with no
    // position.
    if caps.is_empty() && matches!(call.name.as_str(), "first" | "last") {
        return vec![Thread::bare(host.unplaced_ext(), Some(Value::Null))];
    }
    // One table in the context: the ordering reads its rows (spec:
    // The Table), `sort` refusing with the pointer at `sort_by`.
    if caps.len() == 1 && matches!(caps[0].topic, Some(Value::Table(_))) {
        let mut caps = caps;
        let scale = |e: &str| host.scale_of(e);
        let mut c = caps.pop().unwrap();
        let v = match &c.topic {
            Some(Value::Table(t)) => stdlib::table_order_reading(call, t, &scale),
            _ => None,
        };
        c.topic = Some(match v {
            Some(v) => v,
            None => {
                let mut r = stdlib::apply(call, vec![c.topic.take().unwrap()], &scale);
                r.pop().unwrap_or(Value::Null)
            }
        });
        return vec![c];
    }
    // Which threads are still nodes (no topic yet): `unique`
    // tells nodes apart by identity, values by value. An ordering
    // reduction over nodes acts on the NODES and yields node
    // threads (spec: Lists, draft 164): a node stands by its name
    // for the ordering, but no name is materialized as its topic —
    // `@| reverse | :name` reads the core field as before.
    let is_node: Vec<bool> = caps.iter().map(|c| c.topic.is_none()).collect();
    let mut caps: Vec<Thread<H::Ext>> = caps
        .into_iter()
        .map(|mut c| {
            if c.topic.is_none() {
                c.prov = host.prov_at(&c.ext);
            }
            c
        })
        .collect();
    let topic_of = |c: &Thread<H::Ext>| crate::pipeline::effective_topic(c, host);
    match call.name.as_str() {
        // With a locale argument, topics sort by their text
        // under that locale's collation (colligo; codepoint
        // fallback when the feature is compiled out); with
        // `atergo`, in the a tergo order.
        // (ruling 2026-11-11: numbers, instants and quantities keep
        // their own order under any locale; the text order is the
        // call's, else the output locale's)
        "sort" => {
            if stdlib::value_flag(call) {
                record_refusal(stdlib::VALUE_FLAG_OFF_A_RECORD.into());
            }
            let scale = |e: &str| host.scale_of(e);
            // A thread that stands on a bare node is ordered as its
            // NODE, in document order, after every value (spec:
            // Lists, "each class in its own order, and nodes in
            // document order"); its topic stays what it is. (It was
            // keyed by its topic, null for a bare node since the
            // ruling of 2026-11-05: every key was one, and the nodes
            // stayed as they came, `/items/* @| reverse @| sort` the
            // reverse.)
            let keyed: Vec<(Value, Thread<H::Ext>)> = caps
                .into_iter()
                .map(|c| {
                    let key = match &c.topic {
                        None => host.node_ref(&c.ext).unwrap_or(Value::Null),
                        Some(_) => topic_of(&c),
                    };
                    (key, c)
                })
                .collect();
            caps = stdlib::sort_keyed(call, keyed, &scale)
                .into_iter()
                .map(|(_, c)| c)
                .collect();
        }
        _ => {}
    }
    match call.name.as_str() {
        "reverse" => caps.reverse(),
        // `sample`, `shuffle`: the threads at the positions drawn,
        // whole (spec: Random Values). The positions are the ones a
        // list of as many values would give, so the same seed picks
        // the same places of nodes and of values. Under `--replace`
        // a thread drawn twice stands twice.
        "sample" | "shuffle" => match stdlib::drawn_positions(call, caps.len()) {
            Ok(positions) => {
                caps = positions.into_iter().map(|i| caps[i].clone()).collect();
            }
            Err(why) => {
                record_refusal(format!("{}: {why}", call.name));
                return Vec::new();
            }
        },
        "unique" => {
            // A dropped duplicate hands its origins to the
            // survivor: the value was read there too.
            let mut kept: Vec<Thread<H::Ext>> = Vec::new();
            let mut by_node: HashMap<<H::Ext as Attachment>::Key, usize> = HashMap::new();
            let mut by_value: HashMap<crate::value::SortKey, usize> = HashMap::new();
            // A node is itself, whatever it reads as: two
            // characters with the same (or no) text are two.
            // A value is one with every equal value — equal under
            // the value comparison (the sort key), the one rule
            // the reducing `unique` and `unique_by` dedupe by, so
            // the context command, a list topic and a body's
            // headless `unique` count alike.
            let scale = |e: &str| host.scale_of(e);
            // (`--text`: a value by its text; a node by what it is)
            let key_of = |c: &Thread<H::Ext>| topic_of(c).sort_key_with(&scale);
            for (c, node) in caps.drain(..).zip(is_node.iter()) {
                let seen = if *node {
                    by_node.get(&host.intrinsic_key(&c.ext)).copied()
                } else {
                    by_value.get(&key_of(&c)).copied()
                };
                match seen {
                    Some(i) => kept[i].prov.origins.union(&c.prov.origins),
                    None => {
                        if *node {
                            by_node.insert(host.intrinsic_key(&c.ext), kept.len());
                        } else {
                            by_value.insert(key_of(&c), kept.len());
                        }
                        kept.push(c);
                    }
                }
            }
            caps = kept;
        }
        // `first` / `last`: one thread, the first / last n, or a rank
        // band (`first(11..20)`, `last(2..3)`; a negative rank from
        // the other end). An operand that is neither is refused, as
        // after the plain pipe: `@| first($.n)` answered one thread.
        "first" | "last" if stdlib::rank_operand_refusal(call).is_some() => {
            record_refusal(stdlib::rank_operand_refusal(call).expect("checked"));
            return Vec::new();
        }
        "first" => {
            let (s, e) = stdlib::rank_span(call.args.first(), caps.len(), false)
                .unwrap_or((0, caps.len().min(1)));
            caps.truncate(e);
            caps.drain(..s);
        }
        "last" => {
            let (s, e) = stdlib::rank_span(call.args.first(), caps.len(), true)
                .unwrap_or((caps.len().saturating_sub(1), caps.len()));
            caps.truncate(e);
            caps.drain(..s);
        }
        _ => {}
    }
    caps
}

/// Whether a call writes an expression where its command takes a
/// value once: a positional operand the registry lists
/// ([`crate::syntax::registry::value_operand`]) or a numeric option
/// ([`crate::syntax::registry::value_option`]).
fn writes_a_computed_value(call: &FnCall) -> bool {
    use crate::syntax::registry::{value_operand, value_option};
    let mut place = 0;
    call.args.iter().any(|a| match a {
        Arg::Opt { name, value } => {
            matches!(value, Some(v) if !matches!(v, Operand::Lit(_)))
                && value_option(&call.name, name)
        }
        Arg::Named { .. } => false,
        positional => {
            place += 1;
            matches!(positional, Arg::Expr(_)) && value_operand(&call.name, place - 1)
        }
    })
}

/// Whether none of the expressions a call writes for such a value
/// reads anything of a thread ([`reads_a_thread`]): the call is then
/// the same for every thread of a context.
fn no_computed_value_reads_a_thread(call: &FnCall) -> bool {
    use crate::syntax::registry::{value_operand, value_option};
    let mut place = 0;
    call.args.iter().all(|a| match a {
        Arg::Opt {
            name,
            value: Some(v),
        } if !matches!(v, Operand::Lit(_)) && value_option(&call.name, name) => !reads_a_thread(v),
        Arg::Opt { .. } | Arg::Named { .. } => true,
        positional => {
            place += 1;
            match positional {
                Arg::Expr(e) if value_operand(&call.name, place - 1) => !reads_a_thread(e),
                _ => true,
            }
        }
    })
}

/// The call with each such expression replaced by the value `read`
/// gives it.
fn with_values_read(call: &FnCall, read: &mut dyn FnMut(&Operand) -> Value) -> FnCall {
    use crate::syntax::registry::{value_operand, value_option};
    let mut place = 0;
    let mut out = FnCall {
        headless: call.headless,
        name: call.name.clone(),
        args: call
            .args
            .iter()
            .map(|a| match a {
                Arg::Opt {
                    name,
                    value: Some(e),
                } if !matches!(e, Operand::Lit(_)) && value_option(&call.name, name) => Arg::Opt {
                    name: name.clone(),
                    value: Some(Operand::Lit(read(e))),
                },
                Arg::Opt { .. } | Arg::Named { .. } => a.clone(),
                positional => {
                    place += 1;
                    match positional {
                        Arg::Expr(e) if value_operand(&call.name, place - 1) => {
                            operand_read(&call.name, e, read)
                        }
                        other => other.clone(),
                    }
                }
            })
            .collect(),
    };
    // a count that comes to a whole float is that integer (ruling
    // 2026-11-24): `first(4 div 2)` is `first(2)`
    crate::syntax::parser::cast_integers(&mut out);
    out
}

/// A computed operand as read: the value `read` gives it, or, where
/// the command takes a range and the operand is a range a bound of
/// which is computed (`substr(..($.n))`, `substr(($.a)..($.b))`,
/// `first(2..($.k))`), the range of its bounds, each read as a bound
/// of a range in brackets is ([`range_bound`]: an integer, a whole
/// float its integer, a fraction refused). A bound that is no number
/// refuses the query, naming the command. (Such an operand was
/// refused at the parse, or, its start in parentheses, taken for the
/// list the range value yields and read by its first number:
/// `substr(($.n)..5)` answered the one character at `$.n`.)
pub(crate) fn operand_read(
    command: &str,
    e: &Operand,
    read: &mut dyn FnMut(&Operand) -> Value,
) -> Arg {
    let Operand::Range {
        from,
        to,
        step: None,
    } = e
    else {
        return Arg::Lit(read(e));
    };
    if !crate::syntax::registry::range_operand(command) {
        return Arg::Lit(read(e));
    }
    let mut bound = |b: &Option<Box<Operand>>, what: &str| -> Result<Option<i64>, String> {
        b.as_deref()
            .map(|e| crate::pipeline::range_bound(&read(e), what))
            .transpose()
    };
    let bounds = bound(from, "start").and_then(|a| Ok((a, bound(to, "end")?)));
    match bounds {
        Ok((a, b)) => Arg::Range(a, b),
        Err(why) => {
            record_refusal(format!("{command}: {why}"));
            Arg::Lit(Value::Null)
        }
    }
}

/// What an expression yields, as the one value a command takes: the
/// value where it yields one, the list of them otherwise. (None is
/// the empty list, which no count is: a count that reads nothing is
/// refused as that list, not taken for no count.)
fn as_one(mut values: Vec<Value>) -> Value {
    if values.len() == 1 {
        values.pop().expect("one value")
    } else {
        Value::list(values)
    }
}

/// A call's computed values read for a whole context, after the
/// aggregation pipe: one value serves every thread. An expression
/// that reads nothing of a thread ([`reads_a_thread`]) is read once;
/// any other on every thread, and two threads that disagree refuse
/// the command, the two values named. With no thread, the context
/// as a whole reads it, standing on the root.
fn values_for_the_context<H: Host>(
    call: &FnCall,
    caps: &[Thread<H::Ext>],
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Result<FnCall, String> {
    let scale = |e: &str| host.scale_of(e);
    let mut disagreed: Option<String> = None;
    let read = with_values_read(call, &mut |e| {
        let Some(first) = caps.first() else {
            let seed = seed_capsa(caps, host);
            return as_one(eval_operand(
                host,
                &seed.ext,
                e,
                trace,
                seed.scope_unnumbered(peers, outer),
            ));
        };
        if !reads_a_thread(e) {
            return as_one(eval_operand(
                host,
                &first.ext,
                e,
                trace,
                first.scope_unnumbered(peers, outer),
            ));
        }
        let value = as_one(eval_operand(
            host,
            &first.ext,
            e,
            trace,
            first.scope_at(1, peers, outer),
        ));
        if disagreed.is_none() {
            let key = value.sort_key_with(&scale);
            for (i, c) in caps.iter().enumerate().skip(1) {
                let other = as_one(eval_operand(
                    host,
                    &c.ext,
                    e,
                    trace,
                    c.scope_at(i + 1, peers, outer),
                ));
                if other.sort_key_with(&scale) != key {
                    disagreed = Some(format!(
                        "{}: '{}' is read on each thread, and the threads disagree: {value} on \
                         the first, {other} on thread {}. One value for the context is pushed \
                         before the pipe, or reduced inside the operand",
                        call.name,
                        crate::syntax::unparse::operand_text(e),
                        i + 1
                    ));
                    break;
                }
            }
        }
        value
    });
    match disagreed {
        Some(why) => Err(why),
        None => Ok(read),
    }
}

/// Whether an operand reads anything of the thread it is evaluated
/// on: its node, its topic, a regula, a mark, an ordinal. Numbers,
/// text, arithmetic and lists of them read none, nor does a path
/// from the root (`^/a/b`), inside whose own brackets the current
/// node is the candidate's, nor a pipe tail on such a path whose
/// commands answer from what they are handed (`(^/b//w::lower @|
/// unique)`, the other side of a `jaccard`). Anything not known to
/// read none is taken to read one: it is then read on every thread,
/// which answers the same and costs a read for each. (That cost is
/// the whole operand's: a tail on a root path was read once for each
/// thread of the context, and a comparison of two vocabularies that
/// took a third of a second did not end.)
fn reads_a_thread(op: &Operand) -> bool {
    use crate::syntax::ast::Anchor;
    struct Reads {
        found: bool,
        in_path: usize,
    }
    impl visit::Visitor for Reads {
        fn operand(&mut self, o: &Operand) {
            match o {
                Operand::Lit(_) | Operand::Pattern(_) | Operand::Now => {}
                Operand::Arith { .. }
                | Operand::Concat { .. }
                | Operand::Neg(_)
                | Operand::Not(..)
                | Operand::Desc(_)
                | Operand::List(_)
                | Operand::Range { .. }
                | Operand::Coalesce { .. }
                | Operand::Cond { .. }
                | Operand::Group(_)
                | Operand::Typed { .. }
                | Operand::InUnit { .. }
                | Operand::InOffset { .. }
                | Operand::InType { .. } => visit::walk_operand(self, o),
                Operand::Rel {
                    anchor: Anchor::Root,
                    ..
                } => {
                    self.in_path += 1;
                    visit::walk_operand(self, o);
                    self.in_path -= 1;
                }
                Operand::Rel {
                    anchor: Anchor::Current,
                    ..
                } if self.in_path > 0 => visit::walk_operand(self, o),
                // A pipe tail on a path from the root: its threads
                // stand on the path's own nodes, so a command of the
                // tail reads the enclosing thread only through an
                // operand the walk finds (a recall, a mark, the
                // topic), or by being a command that reads more than
                // it is handed.
                Operand::Piped { expr, commands }
                    if matches!(
                        **expr,
                        Operand::Rel {
                            anchor: Anchor::Root,
                            ..
                        }
                    ) =>
                {
                    self.operand(expr);
                    self.in_path += 1;
                    for c in commands {
                        match c {
                            Command::Func(call) | Command::Agg(call)
                                if answers_from_its_input(c, call) =>
                            {
                                visit::walk_call(self, call)
                            }
                            _ => self.found = true,
                        }
                    }
                    self.in_path -= 1;
                }
                _ => self.found = true,
            }
        }
    }
    let mut reads = Reads {
        found: false,
        in_path: 0,
    };
    visit::Visitor::operand(&mut reads, op);
    reads.found
}

/// Whether a command of a pipe tail answers from the values it is
/// handed and its own operands alone: a registered command of the
/// value layer that reduces, or after the plain pipe reads one
/// value. Not a draw at random, which is seated on the thread the
/// expression is read on (spec: Random Values); not a command that
/// reads the context's threads or a node's place, nor a name the
/// registry does not hold, nor a call with a named item, which the
/// walk does not enter.
fn answers_from_its_input(command: &Command, call: &FnCall) -> bool {
    use crate::syntax::registry::{Agg, Layer, canonical, spec};
    let Some(row) = spec(&call.name) else {
        return false;
    };
    if row.layer != Layer::Value
        || matches!(canonical(&call.name), "rnd" | "sample" | "shuffle")
        || call.args.iter().any(|a| matches!(a, Arg::Named { .. }))
    {
        return false;
    }
    match row.agg {
        Some(Agg::Reducing) => true,
        None => row.scalar && matches!(command, Command::Func(_)),
        Some(_) => false,
    }
}

/// The call with every option's expression read in `scope` into its
/// value (ruling 2026-11-06: an option's value reads as an operand, a
/// list held by any expression as the several values); a written
/// value stays as written.
pub(crate) fn resolve_options<H: Host>(
    call: &FnCall,
    host: &H,
    ext: &H::Ext,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> FnCall {
    FnCall {
        headless: call.headless,
        name: call.name.clone(),
        args: call
            .args
            .iter()
            .map(|a| match a {
                Arg::Opt {
                    name,
                    value: Some(e),
                } if !matches!(e, Operand::Lit(_)) => Arg::Opt {
                    name: name.clone(),
                    value: Some(Operand::Lit(operand_scalar(host, ext, e, trace, scope))),
                },
                other => other.clone(),
            })
            .collect(),
    }
}

/// `| f(...)` — a per-thread command on the topic: `apply_command`'s simple-command arm.
pub(crate) fn func_command<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    // `rnd` draws once per thread, from a stream derived by the
    // thread's position, from one (spec: Random Values). One thread
    // alone keeps the position its surroundings gave it: a call
    // inside an expression stands on one thread of the enclosing
    // context, whose position it is.
    let seated = call.name == "rnd"
        && (caps.len() > 1 || crate::pipeline::with_run(|s| s.random_seat.is_none()));
    caps.into_iter()
        .enumerate()
        .flat_map(|(at, c)| {
            let _seat = seated.then(|| crate::pipeline::random_seat(at as u64 + 1));
            let topic = c.topic.clone().unwrap_or(Value::Null);
            let prov = c.prov.flat();
            // Expression arguments evaluate per thread, against
            // its node and register (the spec's Expression
            // Arguments): `levenshtein(::alt)`, `lpad(::width)`;
            // an option's expression value too (`duration(--to=::died)`,
            // draft 203), a literal value staying as written.
            let unresolved = |a: &Arg| {
                matches!(a, Arg::Expr(_))
                    || matches!(a, Arg::Opt { value: Some(v), .. } if !matches!(v, Operand::Lit(_)))
            };
            // (the call as written, for a warning's words)
            let written = call;
            let resolved;
            // (an argument that names a column stays a name:
            // `stdlib::names_columns`)
            let names = |a: &Arg| stdlib::names_columns(&call.name, a);
            let call = if call.args.iter().any(|a| unresolved(a) && !names(a)) {
                resolved = FnCall {
                    headless: false,
                    name: call.name.clone(),
                    args: call
                        .args
                        .iter()
                        .map(|a| match a {
                            // `correlate(t; --on=:col)`: the key is a
                            // column name, not read on the topic (its
                            // table argument still evaluates)
                            a if names(a) => a.clone(),
                            Arg::Expr(e) => operand_read(&call.name, e, &mut |e| {
                                operand_scalar(
                                    host,
                                    &c.ext,
                                    e,
                                    trace,
                                    c.scope_at(at + 1, peers, outer),
                                )
                            }),
                            Arg::Opt {
                                name,
                                value: Some(e),
                            } if !matches!(e, Operand::Lit(_)) => Arg::Opt {
                                name: name.clone(),
                                value: Some(Operand::Lit(operand_scalar(
                                    host,
                                    &c.ext,
                                    e,
                                    trace,
                                    c.scope_at(at + 1, peers, outer),
                                ))),
                            },
                            other => other.clone(),
                        })
                        .collect(),
                };
                &resolved
            } else {
                call
            };
            let scientific;
            let call = if call.name == "clean"
                && host.scientific(&c.ext)
                && !call
                    .args
                    .iter()
                    .any(|a| matches!(a, Arg::Opt { name, .. } if name == "--sci"))
            {
                let mut with = call.clone();
                with.args.push(Arg::Opt {
                    name: "--sci".into(),
                    value: None,
                });
                scientific = with;
                &scientific
            } else {
                call
            };
            // `cell(i; j)` hands back one cell of the table: the row's
            // own part for the column, and no other row's origins.
            let prov = match (&topic, call.name.as_str()) {
                (Value::Table(t), "cell") if c.prov.parts.is_list() => {
                    cell_prov(&c.prov, t, call).unwrap_or(prov)
                }
                _ => prov,
            };
            let out = stdlib::apply_scalar(call, topic, &|e| host.scale_of(e));
            // a command that reads a value, on a thread standing on a
            // node with nothing projected: it read null (NOT_A_VALUE)
            if unprojected(&c, host)
                && reads_a_value(&call.name)
                && out.iter().all(|v| matches!(v, Value::Null))
            {
                use crate::value::ambient::Unread;
                // (a call whose first written operand is a read is
                // told as written, with the piped read)
                crate::value::ambient::record_unprojected_with(
                    &call.name,
                    "|",
                    if out.is_empty() {
                        Unread::Nothing
                    } else {
                        Unread::Null
                    },
                    || {
                        crate::syntax::unparse::fn_call_text(match piped_read(written) {
                            Some(_) => written,
                            None => call,
                        })
                    },
                    || node_path(&c, host),
                    || piped_read(written),
                );
            }
            out.into_iter()
                .map(move |v| c.with_topic(Some(v), prov.clone()))
        })
        .collect()
}

/// The remedy NOT_A_VALUE gives before its general one, for a call
/// whose first written operand is an expression: the piped read.
/// `at = strptime(::stamp; "%m/%d/%Y")` at a field's head reads the
/// row and takes the stamp for its format (head position, 0.79;
/// until then a field's first operand was its input), and it
/// answers null with this warning alone, so the words name the
/// read: printed with its operands read, the call showed a value
/// where `::stamp` was written, and `:: | strptime(…)` would
/// project the row. `None` for a call with no operand, a literal
/// first, or a projection its writer marked as an operand
/// (`levenshtein(&::title)`).
fn piped_read(call: &FnCall) -> Option<String> {
    let at = call
        .args
        .iter()
        .position(|a| !matches!(a, Arg::Opt { .. }))?;
    let Arg::Expr(first) = &call.args[at] else {
        return None;
    };
    if matches!(first, Operand::Lit(_) | Operand::Deref(_)) {
        return None;
    }
    let mut rest = call.clone();
    rest.args.remove(at);
    let read = crate::syntax::unparse::operand_text(first);
    Some(format!(
        "'{read}' is an operand here: where it is the input, pipe it, '{read} | {}'",
        crate::syntax::unparse::fn_call_text(&rest)
    ))
}

/// The provenance of the one cell `cell(i; j)` reads of a table
/// whose parts are its rows: the part of row `i` for column `j`,
/// named or by its ordinal. `None` where the call names no one cell
/// (a range) or the place is out of the table.
fn cell_prov(whole: &Prov, t: &crate::value::Table, call: &FnCall) -> Option<Prov> {
    if whole.parts.len() != t.n_rows() {
        return None;
    }
    let Some(Arg::Lit(Value::Int(i))) = call.args.first() else {
        return None;
    };
    let row = whole
        .parts
        .item(crate::pipeline::resolve_pos(*i, whole.parts.len())?)?;
    let name = match call.args.get(1)? {
        Arg::Lit(Value::Str(name)) => name.clone(),
        Arg::Lit(Value::Int(j)) => t.column_name(crate::pipeline::resolve_pos(*j, t.width())?),
        _ => return None,
    };
    Some(row.field(&name))
}

/// `$| inner` — the map pipe's command over each member of the
/// topic: `apply_command`'s arm for `Command::MapPipe`.
pub(crate) fn map_pipe_command<H: Host>(
    inner: &Command,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    // How many threads the context holds whose items are visited
    // (`$NTHREADS`, `$nthreads` under the pipe): these threads, the
    // count an enclosing map pipe took where one runs, and none
    // where this command was handed one thread of a context.
    let among = if crate::pipeline::run::items_of().is_some() {
        crate::pipeline::run::items_among()
    } else if crate::pipeline::run::handed_one() {
        None
    } else {
        Some(caps.len())
    };
    caps.into_iter()
        .enumerate()
        .map(|(k, mut c)| {
            let (items, was_list) = match c.topic.take() {
                Some(l @ Value::List(_)) => (l.into_items().unwrap_or_default(), true),
                Some(Value::Null) | None => {
                    // Null maps to null: nothing to map over.
                    c.topic = Some(Value::Null);
                    return c;
                }
                Some(other) => (vec![other], false),
            };
            let provs: Vec<Prov> = (0..items.len())
                .map(|i| {
                    if was_list {
                        c.prov.item(i)
                    } else {
                        c.prov.clone()
                    }
                })
                .collect();
            let pseudo: Vec<Thread<H::Ext>> = items
                .into_iter()
                .zip(provs)
                .map(|(v, prov)| c.with_topic(Some(v), prov))
                .collect();
            // each item is its thread's topic: value mode (spec: the
            // map pipe leaves "a thread in value mode"). The
            // command ran in navigation mode, where a bare projection
            // over a null topic reads the node: `@(null; 1) $| ::title`
            // answered the title twice where `map(::title)` answers
            // null for the null (the review of 2026-11-10, pipeline
            // F14).
            // The items are numbered for `$ord`, and `$THREAD` stays
            // this thread's (ruling 2026-11-23; under an enclosing
            // map pipe, the thread's that one runs for).
            let _items = crate::pipeline::run::items_of_thread(
                crate::pipeline::run::items_of()
                    .unwrap_or(k + 1 + crate::pipeline::run::ordinal_base()),
            );
            let _among = crate::pipeline::run::items_among_of(among);
            let (mut out, mut provs): (Vec<Value>, Vec<Prov>) =
                apply_command_in(inner, PipeMode::Value, pseudo, host, trace, outer)
                    .into_iter()
                    .map(|p| (p.topic.unwrap_or(Value::Null), p.prov))
                    .unzip();
            // The map pipe never drops a thread (ruling
            // 2026-11-22: "$| never drops threads, it does not
            // operate on threads"): the items are a group within the
            // thread, not threads beside it. A topic that is no list
            // is a list of that one item: one answer back is the
            // answer itself, none is the empty list (`20 $| [> 100]`
            // is `@()`, where the plain pipe leaves no thread), and
            // several are their list.
            if was_list || out.len() != 1 {
                c.prov = Prov::list(provs);
                c.topic = Some(Value::list(out));
            } else {
                c.prov = provs.pop().unwrap_or_default();
                c.topic = Some(out.pop().expect("len checked"));
            }
            c
        })
        .collect()
}

/// `t |{:k} command` — the fold over the rows (spec: Table
/// Construction, "The fold over the rows"): `apply_command`'s arm
/// for `Command::RowFold`. Each thread's table is partitioned by the
/// key's columns, the command run over each partition as over a
/// table, and the answers bound into one table. A topic that is no
/// table is refused, naming the constructor that reads one.
pub(crate) fn row_fold_command<H: Host>(
    keys: &[String],
    inner: &Command,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    let mut out = Vec::with_capacity(caps.len());
    for mut c in caps {
        // the partitions of a withheld column would say what its
        // values were (spec: omitted data)
        if c.prov.origins.omitted {
            crate::value::ambient::refuse_omitted();
            return Vec::new();
        }
        let t = match c.topic.take() {
            Some(Value::Table(t)) => t,
            other => {
                record_refusal(format!(
                    "the fold over the rows partitions the rows of a table by a column, and \
                     the topic is {}: '| #' reads a table",
                    stdlib::kind_of(&other.unwrap_or(Value::Null))
                ));
                return Vec::new();
            }
        };
        match row_fold(keys, inner, &t, &c, host, trace, outer) {
            Ok((table, prov)) => {
                c.topic = Some(Value::table(table));
                c.prov = prov;
                out.push(c);
            }
            Err(why) => {
                record_refusal(why);
                return Vec::new();
            }
        }
    }
    out
}

/// What a partition's command answered, as the rows it gives the
/// fold's table: a record or one value is one row, a table its rows
/// and a list of records a row for each.
enum FoldAnswer {
    /// One row: the fields of a record, or the one value under its
    /// name.
    One(Vec<(String, Value, Option<crate::ColumnType>)>, Prov),
    /// Several rows: under the names, the first `index` of them the
    /// index the rows keep.
    Rows {
        index: usize,
        names: Vec<String>,
        declared: Vec<Option<crate::ColumnType>>,
        rows: Vec<Vec<Value>>,
        prov: Prov,
    },
}

/// The name of the one column a command's one value stands under in
/// a fold over the rows: the command's, `count`, or the column's
/// where the command reduces a bare projector by `--of`
/// (`min(--of=:Age)` answers `Age`). `None` for an expression, which
/// no command names.
fn row_fold_value_name(inner: &Command) -> Option<String> {
    use crate::syntax::ast::Operand;
    let (Command::Func(call) | Command::Agg(call)) = inner else {
        return None;
    };
    Some(match call.of_expr() {
        Some(Operand::Field { base, name, .. }) if matches!(**base, Operand::Topic) => name.clone(),
        Some(Operand::Lit(Value::Projection { key, .. })) => key.clone(),
        _ => crate::syntax::registry::canonical(&call.name).to_string(),
    })
}

/// One table folded: the table of the answers and its provenance.
fn row_fold<H: Host>(
    keys: &[String],
    inner: &Command,
    t: &crate::Table,
    c: &Thread<H::Ext>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
) -> Result<(crate::Table, Prov), String> {
    let names: Vec<String> = (0..t.width()).map(|j| t.column_name(j)).collect();
    let mut key_cols: Vec<usize> = Vec::with_capacity(keys.len());
    for k in keys {
        // a column of that very name first (a name that begins with
        // the sign was written quoted); else a key under the list
        // sigil, `:@tags`, names the list column `tags`. The two
        // spellings are held to the column's kind as its reads are
        // (spec: The Table, "List columns").
        let j = match names.iter().position(|n| n == k) {
            Some(j) => {
                if t.list_column(j) == Some(true) {
                    return Err(crate::pipeline::run::list_column_read_plain(k));
                }
                j
            }
            None => match crate::syntax::ast::list_read_key(k)
                .and_then(|plain| Some((plain, names.iter().position(|n| n == plain)?)))
            {
                Some((plain, j)) => {
                    if t.list_column(j) == Some(false) {
                        return Err(crate::pipeline::run::single_column_read_as_list(plain));
                    }
                    j
                }
                // refused as wherever a column is read
                None => {
                    return Err(t.no_column(crate::syntax::ast::list_read_key(k).unwrap_or(k)));
                }
            },
        };
        if !key_cols.contains(&j) {
            key_cols.push(j);
        }
    }
    let key_names: Vec<String> = key_cols.iter().map(|&j| names[j].clone()).collect();
    let key_declared: Vec<Option<crate::ColumnType>> =
        key_cols.iter().map(|&j| t.declaration(j)).collect();
    // a partition is the table of its rows without the key's
    // columns: an index column the selector names leaves with them
    let rest: Vec<usize> = (0..t.width()).filter(|j| !key_cols.contains(j)).collect();
    let part_index = (0..t.index).filter(|j| !key_cols.contains(j)).count();
    // the partitions in the order their values are first met, the
    // rows of each in the table's order; the key's equality is the
    // sort key's, as the fold by a regula and `--by` partition, and
    // null is a value like any other
    let scale = |e: &str| host.scale_of(e);
    let mut groups: Vec<(Vec<Value>, Vec<usize>)> = Vec::new();
    let mut by_key: HashMap<Vec<crate::value::SortKey>, usize> = HashMap::new();
    for (i, r) in t.rows().enumerate() {
        let key: Vec<Value> = key_cols.iter().map(|&j| r.get(j)).collect();
        let sort: Vec<crate::value::SortKey> =
            key.iter().map(|v| v.sort_key_with(&scale)).collect();
        match by_key.get(&sort) {
            Some(&g) => groups[g].1.push(i),
            None => {
                by_key.insert(sort, groups.len());
                groups.push((key, vec![i]));
            }
        }
    }
    let tracking = crate::thread::prov::tracking();
    let selector = crate::syntax::unparse::row_fold_selector(keys);
    // the command as written, for the refusal of an answer whose
    // columns have no names
    let written = || {
        let text = crate::syntax::unparse::command(inner);
        text.strip_prefix("| ").unwrap_or(&text).to_string()
    };
    let unnamed = |what: &str, record: String| {
        format!(
            "the fold over the rows lays its results under named columns, and the result of \
             '{}' is {what}: a record names them, '|{{{selector}}} {record}'",
            written()
        )
    };
    // (a held quarq's recall stands bare in a record's field, the
    // spelling the specification gives, `%(fare = &$,q)`)
    let field = || {
        let text = written();
        match inner {
            Command::Expr(Operand::Piped { expr, commands })
                if matches!(**expr, Operand::Seed)
                    && matches!(
                        commands.as_slice(),
                        [Command::Splice(_) | Command::SpliceAs { .. }]
                    ) =>
            {
                text.strip_prefix('(')
                    .and_then(|t| t.strip_suffix(')'))
                    .unwrap_or(&text)
                    .to_string()
            }
            _ => text,
        }
    };
    let value_name = row_fold_value_name(inner);
    let mut answers: Vec<(usize, FoldAnswer)> = Vec::with_capacity(groups.len());
    for (g, (_, members)) in groups.iter().enumerate() {
        let part = t.take_part(members, &rest, part_index);
        let part_prov = match tracking {
            true => Prov::list(members.iter().map(|&i| c.prov.item(i)).collect()),
            false => c.prov.flat(),
        };
        let pseudo = c.with_topic(Some(Value::table(part)), part_prov);
        let mut answered =
            apply_command_in(inner, PipeMode::Value, vec![pseudo], host, trace, outer);
        // (a command that refused answered nothing, and its refusal
        // is the run's: the first one recorded is the one reported)
        // several answers for one partition are the list of them
        let (answer, prov) = match answered.len() {
            0 => continue,
            1 => {
                let a = answered.pop().expect("one answer");
                (a.topic.unwrap_or(Value::Null), a.prov)
            }
            _ => {
                let (values, provs): (Vec<Value>, Vec<Prov>) = answered
                    .into_iter()
                    .map(|a| (a.topic.unwrap_or(Value::Null), a.prov))
                    .unzip();
                (Value::list(values), Prov::list(provs))
            }
        };
        let answer = match answer {
            Value::Record(fields) => FoldAnswer::One(
                fields
                    .iter()
                    .enumerate()
                    .map(|(i, (k, v))| (k.clone(), v.clone(), fields.declaration(i)))
                    .collect(),
                prov,
            ),
            Value::Table(a) => {
                if a.header.is_none() {
                    return Err(unnamed("a table with no header", "%(name = …)".to_string()));
                }
                FoldAnswer::Rows {
                    index: a.index,
                    names: (0..a.width()).map(|j| a.column_name(j)).collect(),
                    declared: (0..a.width()).map(|j| a.declaration(j)).collect(),
                    rows: a.rows_vec(),
                    prov,
                }
            }
            Value::List(items) => {
                // a list of records is a row for each, a null among
                // them a row of nulls, as under `| #`; a list that
                // holds nothing gives no row
                if !items
                    .iter()
                    .all(|v| matches!(v, Value::Record(_) | Value::Null))
                    || (!items.is_empty() && !items.iter().any(|v| matches!(v, Value::Record(_))))
                {
                    return Err(unnamed("a list of values", "%(name = …)".to_string()));
                }
                let read = stdlib::table_reading(Value::List(items))?;
                let Value::Table(a) = read else {
                    unreachable!("the table reading answers a table");
                };
                FoldAnswer::Rows {
                    index: 0,
                    names: (0..a.width()).map(|j| a.column_name(j)).collect(),
                    declared: (0..a.width()).map(|j| a.declaration(j)).collect(),
                    rows: a.rows_vec(),
                    prov,
                }
            }
            one => match &value_name {
                Some(name) => FoldAnswer::One(vec![(name.clone(), one, None)], prov),
                None => {
                    return Err(unnamed(
                        "one value with no name",
                        format!("%(name = {})", field()),
                    ));
                }
            },
        };
        answers.push((g, answer));
    }
    // What the key's columns are follows the kind of the answers,
    // never their count: where every partition answered one row the
    // key is the result's index; where the partitions answered rows
    // one label cannot key them, and the key's columns are plain,
    // first after whatever index the rows keep; kinds that differ
    // between partitions are plain too.
    let keyed = answers
        .iter()
        .all(|(_, a)| matches!(a, FoldAnswer::One(..)));
    let kept_index: usize = {
        let mut kept: Option<(usize, &[String])> = None;
        let mut same = !keyed;
        for (_, a) in &answers {
            match a {
                FoldAnswer::Rows { index, names, .. } => match kept {
                    None => kept = Some((*index, &names[..*index])),
                    Some((n, head)) if n == *index && head == &names[..*index] => {}
                    Some(_) => same = false,
                },
                FoldAnswer::One(..) => same = false,
            }
        }
        match (same, kept) {
            (true, Some((n, _))) => n,
            _ => 0,
        }
    };
    // every row a record: the index the rows keep, the key, then the
    // answer's own fields; the records are laid under one header as
    // records are, the names in the order first met and null where
    // an answer lacks one
    let mut records: Vec<Value> = Vec::new();
    let mut provs: Vec<Prov> = Vec::new();
    for (g, answer) in answers {
        let (key, members) = &groups[g];
        let key_prov = |name: &str| c.prov.item(members[0]).part(name);
        let named_as_key = |name: &String| -> Result<(), String> {
            match key_names.contains(name) {
                true => Err(format!(
                    "the result of '{}' has a column '{name}', the name of a column of the \
                     fold's key: the key heads the result, and the partition holds no such \
                     column",
                    written()
                )),
                false => Ok(()),
            }
        };
        let mut lay = |head: Vec<(String, Value, Option<crate::ColumnType>)>,
                       tail: Vec<(String, Value, Option<crate::ColumnType>)>,
                       prov: &dyn Fn(&str) -> Prov| {
            let mut record = crate::value::Record::new(Vec::new());
            let mut parts: Vec<(String, Prov)> = Vec::new();
            for (name, v, ty) in head {
                if tracking {
                    parts.push((name.clone(), prov(&name)));
                }
                record.push_keyed(Value::Str(name), v, ty);
            }
            for ((name, v), ty) in key_names.iter().zip(key).zip(&key_declared) {
                if tracking {
                    parts.push((name.clone(), key_prov(name)));
                }
                record.push_keyed(Value::Str(name.clone()), v.clone(), ty.clone());
            }
            for (name, v, ty) in tail {
                if tracking {
                    parts.push((name.clone(), prov(&name)));
                }
                record.push_keyed(Value::Str(name), v, ty);
            }
            records.push(Value::Record(record));
            provs.push(Prov::record(parts));
        };
        match answer {
            FoldAnswer::One(fields, prov) => {
                for (name, _, _) in &fields {
                    named_as_key(name)?;
                }
                // (one value's provenance is whole; a record's is
                // read by its field)
                lay(Vec::new(), fields, &|name| prov.part(name));
            }
            FoldAnswer::Rows {
                names,
                declared,
                rows,
                prov,
                ..
            } => {
                for name in &names {
                    named_as_key(name)?;
                }
                for (i, row) in rows.into_iter().enumerate() {
                    let mut cells: Vec<(String, Value, Option<crate::ColumnType>)> = names
                        .iter()
                        .cloned()
                        .zip(row)
                        .zip(declared.iter().cloned())
                        .map(|((name, v), ty)| (name, v, ty))
                        .collect();
                    let tail = cells.split_off(kept_index.min(cells.len()));
                    let row_prov = match tracking {
                        true => prov.item(i),
                        false => Prov::default(),
                    };
                    lay(cells, tail, &|name| row_prov.part(name));
                }
            }
        }
    }
    let prov = match tracking {
        true => Prov::list(provs),
        false => c.prov.flat(),
    };
    // a table with no rows has no partition, and partitions that
    // answered no row leave none: no rows under the key's columns
    if records.is_empty() {
        let empty = crate::Table::typed(Some(key_names.clone()), Vec::new(), key_declared)
            .unwrap_or_else(|_| crate::Table::new(Some(key_names), Vec::new()));
        return Ok((empty, prov));
    }
    let Value::Table(table) = stdlib::table_reading(Value::list(records))? else {
        unreachable!("the table reading answers a table");
    };
    let index = match keyed {
        true => key_names.len(),
        false => kept_index,
    };
    let table = std::sync::Arc::unwrap_or_clone(table).with_index(index);
    Ok((table, prov))
}

/// `| [cond]` as a command — `apply_command`'s filter arm.
pub(crate) fn filter_command<H: Host>(
    cond: &PredExpr,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    // a filter over values that came from a withheld property would
    // reveal them by who survives (spec: omitted data)
    if caps.iter().any(|c| c.prov.origins.omitted) {
        crate::value::ambient::refuse_omitted();
        return Vec::new();
    }
    // A number made of an ordinal word other than the bracket's own
    // picks by the bracket's own ordinal (ruling 2026-11-23): the
    // items' `$ord` in a map pipe's bracket, `$thread` inside
    // parentheses, `$THREAD` at the top of the query. So inside
    // parentheses `@| [$THREAD]` picks as `[$thread = $THREAD]`
    // would. The number is a word of what stands around the bracket,
    // one for all its threads: read once, against the first, as a
    // computed bracket's is (`@| [$.pos]`), a negative one counted
    // from the end. The own word in arithmetic stays the condition
    // it was (`@| [$THREAD mod 2]`, the odd threads); alone it was
    // refused at the parse.
    if let PredExpr::Truthy(op) = cond {
        let own = if crate::pipeline::run::items_of().is_some() {
            Operand::LocalOrdinal
        } else if outer.is_some() {
            Operand::GroupOrdinal
        } else {
            Operand::ThreadOrdinal
        };
        if crate::syntax::local_ordinal::picks_by(op, &own) {
            let Some(first) = caps.first() else {
                return caps;
            };
            let picked = {
                let read = |o: &Operand| {
                    operand_scalar(
                        host,
                        &first.ext,
                        o,
                        trace,
                        first.scope_unnumbered(peers, outer),
                    )
                };
                crate::pipeline::computed_pick(op, &read)
            };
            // (no ordinal where no thread is numbered: the null is
            // the condition it was, and holds for nothing)
            match picked {
                Ok(Some(pred)) => return positional(caps, &pred),
                Ok(None) => {}
                Err(why) => {
                    record_refusal(why);
                    return Vec::new();
                }
            }
        }
        // a range one of whose bounds is the brackets' own ordinal
        // (`@| [1..($THREAD)]` at the top of the query): read once
        // it has no thread to read it for. It was judged by its
        // truth and kept every thread.
        if matches!(op, Operand::Range { .. }) {
            let word = match own {
                Operand::LocalOrdinal => "$ord",
                Operand::GroupOrdinal => "$thread",
                _ => "$THREAD",
            };
            record_refusal(
                crate::syntax::parser::range_reads_a_candidate(op, Some(word))
                    .to_string()
                    .trim_start_matches("parse error: ")
                    .to_string(),
            );
            return Vec::new();
        }
    }
    crate::value::ambient::with_keying(|| filter_threads(cond, caps, host, trace, outer, peers))
}

/// The properties of the cursor's own node that a row predicate
/// reads at its own level (`::name`, no step before it): a pipe
/// tail and a nested path read other topics and are not looked
/// into.
fn properties_read_of_the_cursor(cond: &PredExpr) -> Vec<String> {
    struct Reads(Vec<String>);
    impl visit::Visitor for Reads {
        fn operand(&mut self, o: &Operand) {
            if let Operand::Rel {
                steps,
                projection: Some(Projection::Property(Some(name))),
                anchor: crate::syntax::ast::Anchor::Current,
            } = o
                && steps.is_empty()
            {
                self.0.push(name.clone());
            } else {
                visit::walk_operand(self, o);
            }
        }
        fn command(&mut self, _: &Command) {}
        fn elem(&mut self, _: &PathElem) {}
    }
    let mut v = Reads(Vec::new());
    v.pred(cond);
    v.0
}

/// The rows of a table that a condition keeps, as a table under the
/// same header (spec: Indexing a Value, `t[cond]`): each row stands
/// as the cursor record (`:Age` its cell), keyed by the header or by
/// ordinal on the array face, and `holds` judges it; a table of
/// none is empty. A read of a column the table lacks is refused
/// there (ruling 2026-11-11), and so is a property read (`::floor`)
/// where the table has a column of that name and the thread's node
/// no such property: the row's cell was meant, the one-colon read;
/// `None` then, the refusal recorded.
pub(crate) fn rows_that_hold<H: Host>(
    t: &std::sync::Arc<crate::value::Table>,
    cond: &PredExpr,
    host: &H,
    ext: &H::Ext,
    mut holds: impl FnMut(&Value) -> bool,
) -> Option<(Value, Vec<usize>)> {
    if let Some(name) = properties_read_of_the_cursor(cond)
        .into_iter()
        .find(|name| {
            t.column(name).is_some()
                && matches!(
                    host.project(ext, &Projection::Property(Some(name.clone()))),
                    Value::Null
                )
        })
    {
        record_refusal(crate::pipeline::run::property_read_on_a_row(&name));
        return None;
    }
    let columns: Vec<String> = match &t.header {
        Some(h) => h.clone(),
        None => (1..=t.width()).map(|j| j.to_string()).collect(),
    };
    let mut kept: Vec<Vec<Value>> = Vec::new();
    // (the places of the rows kept, from zero: a row kept keeps its
    // own provenance)
    let mut places: Vec<usize> = Vec::new();
    // (the rows a windowed read in the condition reads around)
    let window = crate::pipeline::run::RowWindow::over(t);
    // (the kinds of the columns hold a cell's read to its spelling)
    crate::pipeline::run::with_table_kinds(t, || {
        crate::pipeline::run::with_table_rows(columns, t.header.is_some(), || {
            for (i, row) in t.rows().enumerate() {
                let record = Value::Record(match &t.header {
                    Some(h) => h.iter().cloned().zip(row.iter()).collect(),
                    None => row
                        .iter()
                        .enumerate()
                        .map(|(j, v)| ((j + 1).to_string(), v))
                        .collect(),
                });
                if crate::pipeline::run::at_window_row(&window, i, || holds(&record)) {
                    kept.push(row.cells());
                    places.push(i);
                }
            }
        })
    });
    Some((Value::table(t.keep_rows(kept)), places))
}

fn filter_threads<H: Host>(
    cond: &PredExpr,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    caps.into_iter()
        .enumerate()
        .filter_map(|(i, mut c)| {
            // A condition piped onto a table topic filtered its rows
            // until 0.73, each judged as the cursor record. Retired
            // (ruling 2026-11-21: "Piping into a predicate filters
            // threads"; the piped value forms are "refused, naming the
            // glued form, never re-read"): the rows are filtered by the
            // bracket written on the table, `#[:Age > 30]`, read by
            // [`rows_that_hold`].
            if let Some(Value::Table(_)) = &c.topic {
                let written = crate::syntax::unparse::pred_expr(cond);
                record_refusal(format!(
                    "'[{written}]' piped onto a table is retired: after a pipe a bracket is a \
                     condition on the thread. The rows are filtered without the pipe, on the \
                     command that answers the table ('#[{written}]') or on the topic \
                     ('$_[{written}]')"
                ));
                return None;
            }
            let scope = c.scope_at(i + 1, peers, outer);
            // A thread that carries a correlation witness is
            // tested UNDER it — the pipeline filter is the
            // WHERE clause, null-propagating over a null
            // witness slot (so `[not $*1::x]` is the anti-
            // join), never a re-search of the trace. Without
            // a witness, the existential runs as in
            // navigation position.
            let hit = if !host.witnessed(&c.ext) {
                host.exists_binding(&c.ext, &[cond], trace, scope)
            } else {
                eval_pred_expr(host, &c.ext, cond, trace, scope)
            };
            if !hit {
                return None;
            }
            // A successful pattern match in the filter binds its
            // groups for later commands ($1 …); a filter without one
            // leaves earlier captures intact.
            // A named group is a capture, not a push: `%+:year`
            // is the match's, `$.year` the capsa's — the push is
            // explicit (`| .year(%+:year)`, or `| %+ | .%`).
            let groups = extract_captures(cond, host, &c.ext, trace, scope);
            if let Some(groups) = groups {
                c.captured = Some(std::sync::Arc::new(groups));
            }
            Some(c)
        })
        .collect()
}

/// The column a bare field read names on a table (`:col`, the form
/// an index key is rewritten to): the fast paths' key.
fn bare_column(e: &Operand, t: &crate::Table) -> Option<usize> {
    let Operand::Field {
        base,
        name,
        bare: true,
    } = e
    else {
        return None;
    };
    if !matches!(**base, Operand::Topic) {
        return None;
    }
    // (a list column is no bare column here: its read takes the
    // list sigil, and the key written without it is read on the
    // row, where it is refused naming the other spelling)
    (0..t.width())
        .find(|&j| t.column_name(j) == *name)
        .filter(|&j| !t.holds_structures() || t.list_column(j) != Some(true))
}

/// A keyed command over a table whose every key is a bare column
/// read, ranked by the columns themselves: `None` where a key is
/// anything else (an expression, a quarq), which reads a record per
/// row as before.
fn keyed_by_columns<H: Host>(
    call: &FnCall,
    t: &crate::Table,
    host: &H,
) -> Option<(Value, Vec<usize>)> {
    let (count, key_args): (Option<&Arg>, &[Arg]) = match call.args.split_first() {
        Some((sel @ (Arg::Lit(Value::Int(_)) | Arg::Range(_, _)), rest))
            if matches!(call.name.as_str(), "top" | "bottom") =>
        {
            (Some(sel), rest)
        }
        _ => (None, &call.args),
    };
    let desc_all = call.name == "sort_by" && stdlib::desc_flag(call);
    let mut keys: Vec<(usize, bool)> = Vec::new();
    for a in key_args {
        match a {
            Arg::Expr(e) => {
                let (inner, desc) = match e {
                    Operand::Desc(inner) => (inner.as_ref(), true),
                    other => (other, false),
                };
                keys.push((bare_column(inner, t)?, desc != desc_all));
            }
            Arg::Lit(Value::Quarq(_)) => return None,
            Arg::Hole(_)
            | Arg::Lit(_)
            | Arg::Key(_)
            | Arg::Range(_, _)
            | Arg::Named { .. }
            | Arg::Opt { .. }
            | Arg::Pairs { .. } => {}
        }
    }
    if keys.is_empty() {
        return None;
    }
    let dirs: Vec<bool> = keys.iter().map(|(_, d)| *d).collect();
    let columns: Vec<Vec<Value>> = keys.iter().map(|(j, _)| t.column_cells(*j)).collect();
    let keyed: Vec<(Vec<Value>, usize)> = (0..t.n_rows())
        .map(|i| (columns.iter().map(|c| c[i].clone()).collect(), i))
        .collect();
    drop(columns);
    // `--locale=tag`: text keys under that locale's collation;
    // without it under the output locale's, as the bare `sort`
    // (rulings 2026-11-11); `--locale=C` by code point; every other
    // key as it compares anywhere
    let collate = stdlib::keyed_text_order(call);
    let idx: Vec<usize> = rank_keyed(call, count, keyed, &dirs, collate.as_deref(), &|v| {
        v.sort_key_with(&|e| host.scale_of(e))
    })
    .into_iter()
    .map(|(_, i)| i)
    .collect();
    Some((Value::table(t.take_rows(&idx)), idx))
}

/// A keyed thread command over a table or list VALUE (ruling
/// 2026-11-05): the rows (the items) stand as threads, each its
/// record (its item) as the topic, ranked as the command ranks
/// threads; the survivors rebuild the table with its index, name
/// and declarations (the list). `:::index` as a key is the row's
/// label — the index column, the tuple of them under several.
fn keyed_over_value<H: Host>(
    call: &FnCall,
    mut c: Thread<H::Ext>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Thread<H::Ext> {
    let topic = c.topic.take();
    let make = |v: Value| c.with_topic(Some(v), c.prov.clone());
    // Where the value keeps a part an item or a row, each stands as a
    // thread with its own, and what the command keeps answers with the
    // parts of the kept (AS115 (b): `sort_by`, `top` and their kind had
    // one list of origins for the whole).
    let n_parts = match &topic {
        Some(Value::List(items)) => Some(items.len()),
        Some(Value::Table(t)) => Some(t.n_rows()),
        _ => None,
    };
    let parted = crate::thread::prov::tracking() && n_parts == Some(c.prov.parts.len());
    let part_of = |v: Value, at: usize| match parted {
        true => c.with_topic(Some(v), c.prov.item(at)),
        false => make(v),
    };
    let mut kept_parts: Option<Prov> = None;
    let answer = match topic {
        Some(Value::Table(t)) => {
            let names: Vec<String> = (0..t.width()).map(|j| t.column_name(j)).collect();
            let call = index_key_as_columns(call, &t, &names);
            // every key a bare column read: the keys straight from the
            // columns, the kept rows gathered, no record per row (the
            // columnar round, 2026-11-06)
            if let Some((answer, places)) = keyed_by_columns(&call, &t, host) {
                c.topic = Some(answer);
                c.prov = match parted {
                    true => c.prov.picked(&places),
                    false => c.prov.flat(),
                };
                return c;
            }
            let rows: Vec<Thread<H::Ext>> = t
                .rows()
                .enumerate()
                .map(|(at, r)| {
                    part_of(
                        Value::record(names.iter().cloned().zip(r.iter()).collect()),
                        at,
                    )
                })
                .collect();
            // a key naming a column the table lacks is refused on
            // the row (ruling 2026-11-11)
            let kept = crate::pipeline::run::with_table_kinds(&t, || {
                crate::pipeline::run::with_table_rows(names.clone(), t.header.is_some(), || {
                    keyed_agg(&call, rows, host, trace, outer, peers)
                })
            });
            let rows: Vec<Vec<Value>> = kept
                .iter()
                .map(|m| match &m.topic {
                    Some(Value::Record(f)) => names
                        .iter()
                        .map(|n| f.get(n).cloned().unwrap_or(Value::Null))
                        .collect(),
                    _ => vec![Value::Null; names.len()],
                })
                .collect();
            if parted {
                kept_parts = Some(Prov::list(kept.iter().map(|m| m.prov.clone()).collect()));
            }
            match Ok::<crate::Table, String>(t.keep_rows(rows)) {
                Ok(nt) => Value::table(nt),
                Err(why) => {
                    record_refusal(format!("{}: {why}", call.name));
                    Value::Null
                }
            }
        }
        Some(Value::List(items)) => {
            let threads: Vec<Thread<H::Ext>> = items
                .iter()
                .cloned()
                .enumerate()
                .map(|(at, item)| part_of(item, at))
                .collect();
            let kept = keyed_agg(call, threads, host, trace, outer, peers);
            if parted {
                kept_parts = Some(Prov::list(kept.iter().map(|m| m.prov.clone()).collect()));
            }
            Value::list(
                kept.iter()
                    .map(|m| crate::pipeline::effective_topic(m, host))
                    .collect(),
            )
        }
        other => other.unwrap_or(Value::Null),
    };
    c.topic = Some(answer);
    c.prov = kept_parts.unwrap_or_else(|| c.prov.flat());
    c
}

/// The call with `:::index` among its keys spelled as the index
/// column(s) a row record carries: one column its field, several a
/// list of them.
fn index_key_as_columns(call: &FnCall, t: &crate::Table, names: &[String]) -> FnCall {
    use crate::syntax::ast::{Anchor, Projection};
    if t.index == 0 {
        return call.clone();
    }
    let label = || -> Operand {
        let fields: Vec<Operand> = names[..t.index]
            .iter()
            .map(|n| Operand::Field {
                base: Box::new(Operand::Topic),
                name: n.clone(),
                bare: true,
            })
            .collect();
        if fields.len() == 1 {
            fields.into_iter().next().expect("one")
        } else {
            Operand::List(fields)
        }
    };
    let is_index = |o: &Operand| {
        matches!(
            o,
            Operand::Rel { steps, projection: Some(Projection::AdapterMeta(k)), anchor: Anchor::Current }
                if steps.is_empty() && k == "index"
        )
    };
    let mut call = call.clone();
    for a in call.args.iter_mut() {
        if let Arg::Expr(e) = a {
            match e {
                Operand::Desc(inner) if is_index(inner) => *inner = Box::new(label()),
                o if is_index(o) => *o = label(),
                _ => {}
            }
        }
    }
    call
}

/// A key column of a grouped reduction: its name, and how a
/// projector spelled it, `Some(true)` under the list sigil
/// (`--by=:@tags`), `Some(false)` plain (`--by=:col`), `None` where
/// no projector names it (a name in quotes, a computed list).
type ByKey = (String, Option<bool>);

/// The key columns of a grouped reduction, from `--by=:col` /
/// `--by=(:a; :b)` (ruling 2026-11-05); `None` without the option.
/// A list column is named by its own projector, `--by=:@tags`, as
/// wherever a projector names a column (spec: The Table, "List
/// columns": "in an option that names a column"): the spelling goes
/// with the name, for [`grouped_reduction`] to hold to the column's
/// kind. (`:@tags` was evaluated as any expression is, and the first
/// row's list was read for the names of columns: `--by names column
/// '3, 5'`.)
fn by_option(call: &FnCall, eval: &dyn Fn(&Operand) -> Value) -> Option<Vec<ByKey>> {
    fn named(v: &Value) -> Vec<ByKey> {
        stdlib::index_levels(v)
            .into_iter()
            .map(|(n, _)| (n, None))
            .collect()
    }
    fn key_of(o: &Operand, eval: &dyn Fn(&Operand) -> Value) -> Vec<ByKey> {
        // `:Sex`, `:@tags` as the option's expression: the column's
        // name and its spelling
        if let Some((name, sigil)) = stdlib::column_projector(o) {
            return vec![(name.to_string(), Some(sigil))];
        }
        match o {
            Operand::Lit(v) => named(v),
            Operand::Typed { inner, .. }
            | Operand::InUnit { inner, .. }
            | Operand::InOffset { inner, .. }
            | Operand::InType { inner, .. } => key_of(inner, eval),
            // `(:Sex; :Pclass)` — the tuple of keys
            Operand::List(items) => items.iter().flat_map(|i| key_of(i, eval)).collect(),
            // any expression answering a list, or a name (ruling 2026-11-06)
            other => named(&eval(other)),
        }
    }
    // the option repeated gathers its keys in the order written
    let mut keys: Vec<ByKey> = Vec::new();
    let mut seen = false;
    for a in &call.args {
        if let Arg::Opt { name, value } = a
            && name == "--by"
        {
            seen = true;
            if let Some(v) = value {
                keys.extend(key_of(v, eval));
            }
        }
    }
    seen.then_some(keys)
}

/// `--by`: the rows grouped by the key columns, each group reduced
/// column by column (`Age_mean`, `Fare_count`), or by the `--of`
/// expression read on the group's table (`Age_min` for a bare
/// column projector, else the reducer's name); the answer indexed
/// by the keys, composite for several.
#[allow(clippy::too_many_arguments)]
fn grouped_reduction<H: Host>(
    call: &FnCall,
    of: Option<&Operand>,
    t: &crate::Table,
    keys: &[ByKey],
    host: &H,
    ext: &H::Ext,
    trace: &H::Trace,
    scope: Scope<'_, H::Ext>,
) -> Result<Value, String> {
    if keys.is_empty() {
        return Err("--by names the key column: --by=:col, --by=(:a; :b)".into());
    }
    let names: Vec<String> = (0..t.width()).map(|j| t.column_name(j)).collect();
    let mut key_cols: Vec<usize> = Vec::with_capacity(keys.len());
    for (k, spelled) in keys {
        match names.iter().position(|n| n == k) {
            Some(j) => {
                // a projector's spelling is held to the column's kind
                if let Some(sigil) = *spelled
                    && let Some(why) =
                        stdlib::named_column_kind_at("--by=", k, sigil, t.list_column(j))
                {
                    return Err(why);
                }
                key_cols.push(j)
            }
            None => {
                return Err(format!(
                    "--by names column '{k}', and the table has no such column (its columns: {})",
                    names.join(", ")
                ));
            }
        }
    }
    // the reduced columns: every data column but the keys; an index
    // the input had is dropped unless `--by` names it
    let data: Vec<usize> = (t.index..t.width())
        .filter(|j| !key_cols.contains(j))
        .collect();
    let reducer = {
        let canonical = crate::syntax::registry::canonical(&call.name).to_string();
        // `percentile(25)` → `percentile25`
        match call.args.iter().find(|a| matches!(a, Arg::Lit(_))) {
            Some(Arg::Lit(v)) if canonical == "percentile" => {
                format!("{canonical}{}", v.display_form())
            }
            _ => canonical,
        }
    };
    let stripped = {
        let mut c = call.without_of();
        c.args
            .retain(|a| !matches!(a, Arg::Opt { name, .. } if name == "--by"));
        c
    };
    // the groups, in order of first appearance: a row joins the
    // group of its key as the fold partitions (`partition_by`, the
    // sort key's equality), found in one probe. (The key was
    // compared by structure in a scan of the groups so far, so
    // `count(--by=:k)` and `| .g(:k) @|{.g} count` could disagree,
    // and 40,000 keys took seconds.)
    let scale = |e: &str| host.scale_of(e);
    let mut groups: Vec<(Vec<Value>, Vec<usize>)> = Vec::new();
    let mut by_key: HashMap<Vec<crate::value::SortKey>, usize> = HashMap::new();
    for (i, r) in t.rows().enumerate() {
        let key: Vec<Value> = key_cols.iter().map(|&j| r.get(j)).collect();
        let sort: Vec<crate::value::SortKey> =
            key.iter().map(|v| v.sort_key_with(&scale)).collect();
        match by_key.get(&sort) {
            Some(&g) => groups[g].1.push(i),
            None => {
                by_key.insert(sort, groups.len());
                groups.push((key, vec![i]));
            }
        }
    }
    let mut header: Vec<String> = key_cols.iter().map(|&j| names[j].clone()).collect();
    let mut declared: Vec<Option<crate::ColumnType>> =
        key_cols.iter().map(|&j| t.declaration(j)).collect();
    let one = |cells: Vec<Value>| -> Value {
        stdlib::apply(&stripped, cells, &|e| host.scale_of(e))
            .into_iter()
            .next()
            .unwrap_or(Value::Null)
    };
    let mut rows: Vec<Vec<Value>> = Vec::with_capacity(groups.len());
    let switch = |long: &str, short: &str| {
        call.args
            .iter()
            .any(|a| matches!(a, Arg::Opt { name, value: None } if name == long || name == short))
    };
    match of {
        // `count(--by=:k)` counts the group's rows, nulls included,
        // as `count` over a table counts rows: the one column
        // `count`; `--values` / `--nulls` count per column, named
        // `col_count` / `col_nulls` (draft.213)
        None if reducer == "count" && !switch("--values", "-v") && !switch("--nulls", "-n") => {
            header.push("count".to_string());
            declared.push(None);
            for (key, members) in &groups {
                let mut row = key.clone();
                row.push(Value::Int(members.len() as i64));
                rows.push(row);
            }
        }
        None => {
            let suffix = if reducer == "count" && switch("--nulls", "-n") {
                "nulls"
            } else {
                reducer.as_str()
            };
            for &j in &data {
                header.push(format!("{}_{suffix}", names[j]));
                declared.push(None);
            }
            for (key, members) in &groups {
                let mut row = key.clone();
                for &j in &data {
                    let cells: Vec<Value> = members.iter().map(|&i| t.cell(i, j)).collect();
                    row.push(one(cells));
                }
                rows.push(row);
            }
        }
        Some(expr) => {
            let column = match expr {
                Operand::Field { base, name, .. } if matches!(**base, Operand::Topic) => {
                    Some(name.clone())
                }
                Operand::Lit(Value::Projection { key, .. }) => Some(key.clone()),
                _ => None,
            };
            // the group's table leaves its keys out, so `--of` reading
            // a key reads a column that is not there: said in the
            // option's words (it answered null per group)
            if let Some(c) = &column
                && keys.iter().any(|(k, _)| k == c)
            {
                return Err(format!(
                    "--of reads '{c}', the column the rows are grouped by: a group's table \
                     leaves its keys out (the key is the result's index)"
                ));
            }
            header.push(match &column {
                Some(c) => format!("{c}_{reducer}"),
                None => reducer.clone(),
            });
            declared.push(None);
            for (key, members) in &groups {
                // the group's table, the keys left out, the expression
                // read on it as `--of` reads it on the whole
                let group_rows: Vec<Vec<Value>> = members
                    .iter()
                    .map(|&i| data.iter().map(|&j| t.cell(i, j)).collect())
                    .collect();
                let group = Value::table(
                    crate::Table::new(
                        Some(data.iter().map(|&j| names[j].clone()).collect()),
                        group_rows,
                    )
                    .with_levels(t.levels),
                );
                let value = group_value(
                    host,
                    ext,
                    expr,
                    trace,
                    Scope {
                        topic: Some(&group),
                        prov: None,
                        members: &[],
                        ..scope
                    },
                );
                let reduced = match value {
                    Value::List(items) => one(items.to_vec()),
                    other => one(vec![other]),
                };
                let mut row = key.clone();
                row.push(reduced);
                rows.push(row);
            }
        }
    }
    let n = key_cols.len();
    crate::Table::typed(Some(header), rows, declared)
        .map(|nt| Value::table(nt.with_index(n).with_levels(t.levels)))
}

/// `--of=expr` (spec: Aggregating Pipe, draft 164): the expression
/// read on each thread in turn — its own topic, position and memory
/// in reach — as the value the reduction takes; a null result is a
/// missing value, as the reduction treats one.
fn of_values<H: Host>(
    expr: &Operand,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    caps.into_iter()
        .enumerate()
        .map(|(i, mut c)| {
            let scope = c.scope_at(i + 1, peers, outer);
            let (value, o) = capture(|| group_value(host, &c.ext, expr, trace, scope));
            c.topic = Some(value);
            c.prov = Prov::leaf(o);
            c
        })
        .collect()
}

/// [`of_values`] over threads read where they stand: the values the
/// reduction takes, each thread's own read of the expression, no
/// thread moved or copied. For the members a body's seed reads in
/// its scope (`Members::OfScope`).
fn of_values_in_place<H: Host>(
    expr: &Operand,
    threads: &[Thread<H::Ext>],
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> (Vec<Value>, Option<Vec<Origins>>) {
    // (what each read noted is kept in a run that tracks its values'
    // origins, and dropped as it was in one that does not)
    let mut origins = crate::thread::prov::tracking().then(Vec::new);
    let values = threads
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let scope = c.scope_at(i + 1, peers, outer);
            let (value, read) = capture(|| group_value(host, &c.ext, expr, trace, scope));
            if let Some(origins) = origins.as_mut() {
                origins.push(read);
            }
            value
        })
        .collect();
    (values, origins)
}

/// The aggregates that reveal nothing of the values they are given
/// (spec: omitted data): a count, and the renderers that print what
/// is there. Of the commands `agg_command` is handed: the selections
/// and the structural ones (`first`, `collapse`, `tree`, `edges`, …)
/// have arms of their own before it. `pretty` prints what `csv`
/// prints (spec: "`@| csv` and `@| pretty` print it as one"), and was
/// refused over a withheld property where `csv` went on: it was no
/// name of the list. (The list named six words that are no commands
/// instead, `yaml`, `toml`, `tsv`, `md`, `text` and `explain`: each is
/// refused by the parser, and none reached it. The review of
/// 2026-12-17, commands-stdlib D1 and values D4.)
const OMISSION_SAFE: &[&str] = &[
    "count", "json", "jsonl", "kaiv", "xml", "csv", "pretty", "html", "atrep", "copy",
];

/// `@| f(...)` — an aggregate over the whole context (or each
/// partition): `apply_command`'s aggregate arm.
pub(crate) fn agg_command<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
) -> Vec<Thread<H::Ext>> {
    // an aggregate over values from a withheld property would reveal
    // them (spec: omitted data); a count or a rendering does not
    if !OMISSION_SAFE.contains(&call.name.as_str()) && caps.iter().any(|c| c.prov.origins.omitted) {
        crate::value::ambient::refuse_omitted();
        return Vec::new();
    }
    // The output boundary is the tool's: `qua`, `quai` and the
    // session take `@| encoding(LABEL)` off the end of a query
    // and encode what they print. Reaching the executor means
    // it stood somewhere else, or the host does not encode.
    if call.name == "encoding" {
        // (the example carries the label that was written: it named
        // windows-1251 whatever the query asked for)
        let label = call
            .args
            .iter()
            .find_map(|a| match a {
                Arg::Lit(l) => Some(l.to_string().replace('"', "")),
                _ => None,
            })
            .unwrap_or_else(|| "LABEL".to_string());
        record_refusal(format!(
            "the encoding command stands last: '… @| csv @| encoding({label})'; \
             the tool that prints the output applies it"
        ));
        return Vec::new();
    }
    if call.name == "copy" {
        record_refusal(
            "copy stands last and is the tool's: the host that prints the output applies it; this host does not copy, or the command stood inside a subcontext's body"
                .into(),
        );
        return Vec::new();
    }
    // `@| csv(title; year)` / `@| pretty(…)` over nodes: the
    // named columns are the nodes' properties, as they are a
    // record's fields — a node stands for the record of the
    // columns asked of it.
    let columns: Vec<&str> = if matches!(call.name.as_str(), "csv" | "pretty") {
        stdlib::split_csv_delimiter(call)
            .1
            .iter()
            .filter_map(|a| match a {
                Arg::Lit(Value::Str(s)) => Some(s.as_str()),
                _ => None,
            })
            .collect()
    } else {
        Vec::new()
    };
    let topics: Vec<Value> = caps
        .iter()
        .map(|c| match &c.topic {
            Some(t) => t.clone(),
            // `@| #` over nodes: a node contributes the record of its
            // properties (a CSV row its columns), so `/* @| #` is the
            // frame; a node with none stands by its scalar (a sample).
            None if call.name == "#" => host.node_to_json(&c.ext),
            None if !columns.is_empty() => Value::Record(
                columns
                    .iter()
                    .map(|col| {
                        (
                            col.to_string(),
                            host.property_of(&c.ext, col).unwrap_or(Value::Null),
                        )
                    })
                    .collect(),
            ),
            // `@| csv` / `@| pretty` with no column named: a node
            // with no projection rides the `value` column as its
            // locator, as the plain output prints it and as the flag
            // draws it (the user's ruling of 2026-11-26: "The
            // commands draw a bare node as its locator where no
            // column is named … The flag and the command then agree
            // in every shape"). It was null, as in a reduction, and
            // the column a run of empty cells.
            None if matches!(call.name.as_str(), "csv" | "pretty") => {
                host.node_ref(&c.ext).unwrap_or(Value::Null)
            }
            // `@| json`, `@| jsonl` and `@| kaiv`: a thread that stands
            // on a node with nothing projected is written as the node's
            // subtree, as `| json` writes it there (spec: Output
            // Commands, "after either pipe"; the user's ruling of
            // 2026-12-21, L6 (a)). `//book @| json` was `[null, null]`,
            // with no word.
            None if matches!(call.name.as_str(), "json" | "jsonl" | "kaiv")
                && host.node_ref(&c.ext).is_some() =>
            {
                host.node_to_json(&c.ext)
            }
            // a thread that never projected reduces as `$_` reads
            // it: null (ruling 2026-11-05: `@_` is the list of the
            // `$_`, and a reduction reads the same list)
            None => crate::pipeline::effective_topic(c, host),
        })
        .collect();
    // The combinations family combines values, and bare nodes
    // have none (a node is not its name), so they would combine
    // into a silent nothing; the command says what to write
    // instead.
    if matches!(call.name.as_str(), "combinations" | "pairs" | "triples")
        && caps.len() > 1
        && caps.iter().all(|c| c.topic.is_none())
        && topics
            .iter()
            .filter(|t| !matches!(t, Value::Null))
            .map(|t| t.to_string())
            .collect::<std::collections::HashSet<_>>()
            .len()
            <= 1
    {
        record_refusal(format!(
            "'{0}' combines values, and these nodes have none to tell \
                 them apart (a bare node reads as null): project a value \
                 first — '| ::title @| {0}'",
            call.name
        ));
        return Vec::new();
    }
    // The reduction's origins: every reduced value's, bounded.
    let mut origins = Origins::default();
    for c in &caps {
        match &c.topic {
            Some(_) => origins.union(&c.prov.origins),
            None => origins.insert(host.origin_at(&c.ext)),
        }
    }
    // The reduction's one thread has no position (spec: Aggregating
    // Pipe): `$$_` and `$-` are null after it, and navigation
    // continues only where the query says from where (`$$__/…`, a
    // mark).
    let node = host.unplaced_ext();
    // A reduction that hands back one of its inputs (max,
    // min, first, last, unique, sort, reverse) keeps that
    // input's origins, so `((!$_:%origin:id))` after `@| max`
    // lands on the winner; a computed reduction (sum, count,
    // avg) keeps the union.
    let selects = matches!(call.name.as_str(), "max" | "min");
    let per_input: Vec<Origins> = if selects {
        caps.iter()
            .map(|c| match &c.topic {
                Some(_) => c.prov.origins.clone(),
                None => {
                    let mut o = Origins::default();
                    o.insert(host.origin_at(&c.ext));
                    o
                }
            })
            .collect()
    } else {
        Vec::new()
    };
    let inputs = if selects { topics.clone() } else { Vec::new() };
    // The reduction keeps the regulae its inputs all share: a
    // single thread keeps its whole register across an aggregate,
    // and what every row pushed alike is still readable after.
    let register = shared_register(&caps);
    // `@| #` over the rows of a source whose rows are of one shape
    // keeps the source's column order, a column a row lacks null
    // (ruling 2026-11-06); anything else aggregates as before
    let shape = (call.name == "#" && caps.iter().all(|c| c.topic.is_none()))
        .then(|| caps.first().and_then(|c| host.row_shape(&c.ext)))
        .flatten();
    let outputs: Vec<Value> = match shape {
        Some(cols) => match stdlib::table_command_shaped(call, Value::list(topics), Some(&cols)) {
            Ok(v) => vec![v],
            Err(why) => {
                record_refusal(format!("#: {why}"));
                vec![Value::Null]
            }
        },
        // the gather is the list of the threads' topics, one item
        // per thread (rulings 2026-11-22: "| @ and @| @ should always
        // return a list"; of its edges, "first three ok, keep the
        // rest"). One thread answered its bare value, one thread
        // holding a list that list, one holding a record a refusal,
        // and no thread no thread, so the shape followed the count:
        // they are `@(v)`, `@(@(5; 6))`, `@(%(t = "Anna Karenina"))` and `@()`.
        // KEPT: a null topic stays null, and one thread holding a
        // table, a record of columns or a library value is opened
        // into its rows as threads, the one spelling that makes row
        // threads of a table.
        None if matches!(call.name.as_str(), "@" | "rows") && gathers_as_items(&topics) => {
            vec![Value::list(topics)]
        }
        // The context is read as a list (spec: Commands of the
        // Aggregation Pipe), and "a reducer over a list of records of
        // one shape reduces the table the list would build, column
        // by column, `| mean` answering the record of the means":
        // threads that hold such records are that list, as `@| @ |
        // mean` has read them (the user's ruling of 2026-11-29,
        // relayed by lang: the engine follows the sentence on both
        // pipes). It answered null and told NOT_NUMERIC of every
        // record.
        None => {
            let scale = |e: &str| host.scale_of(e);
            // (The command is asked first, and the records are handed
            // over as they are: every command after `@|` over threads
            // of records, a `count` and the gather among them, paid
            // for a copy of all of them made to ask a question that
            // was not theirs. 300k whole rows under `@| count` took
            // 0.90 s for 0.76; pin 55's timings.)
            let by_column = crate::syntax::registry::spec(&call.name).is_some_and(|s| s.by_column)
                && matches!(topics.first(), Some(Value::Record(_)));
            if by_column {
                let list = Value::list(topics);
                match stdlib::reduce_structure(call, &list, &scale) {
                    Some(record) => vec![record],
                    None => {
                        let items = match list {
                            Value::List(items) => {
                                std::sync::Arc::try_unwrap(items).unwrap_or_else(|a| (*a).clone())
                            }
                            _ => Vec::new(),
                        };
                        stdlib::apply(call, items, &scale)
                    }
                }
            } else if call.name == "type" {
                // `@| type` names the list of the peers' topics, for
                // one thread as for several: "`@| f` is `f(@_)`",
                // and after the aggregation pipe "the topic is the
                // list of the peers' topics" (spec). The command is
                // handed that list as its one value. (One thread's
                // own type was answered, `int` for `@(5) | ... @|
                // type` and the column words after `@| #`, and
                // `list` from two threads on: the count of threads
                // decided, as the retired lone-list rule did, and
                // the same command in a field after `@|` said
                // `list`. The plain pipe's `| type` reads the one
                // value in front of it through the same library
                // call, so the difference is made here. The review
                // of 2026-12-17, commands-stdlib W4, read by lang on
                // 2026-12-18.)
                stdlib::apply(call, vec![Value::list(topics)], &scale)
            } else {
                stdlib::apply(call, topics, &scale)
            }
        }
    };
    // a reducer of values over threads standing on a node with
    // nothing projected: each is read as null (NOT_A_VALUE)
    if reduces_the_context(&call.name) {
        for c in caps.iter().filter(|c| unprojected(c, host)) {
            crate::value::ambient::record_unprojected(
                &call.name,
                "@|",
                crate::value::ambient::Unread::ReadNull,
                || crate::syntax::unparse::fn_call_text(call),
                || node_path(c, host),
            );
        }
    } else if gathers_topics(&call.name) {
        // a reshape gathers the topics of the context, and such a
        // thread has none: a null for each, told the same way. A
        // container's bare projection is null as well, so the record
        // of the node is named first (lang's reading of 2026-12-18:
        // `@| @` "answers the list of the topics"; fix F29).
        for c in caps.iter().filter(|c| unprojected(c, host)) {
            crate::value::ambient::record_unprojected_with(
                &call.name,
                "@|",
                crate::value::ambient::Unread::ReadNull,
                || crate::syntax::unparse::fn_call_text(call),
                || node_path(c, host),
                || {
                    Some(format!(
                        "read each node as its record first: '| % @| {}'",
                        crate::syntax::unparse::fn_call_text(call)
                    ))
                },
            );
        }
    }
    // A gather keeps each item's provenance beside the union: the
    // list has one part per item (spec: Provenance of a Value), so an
    // item read back, `@| @ | $_[2]`, answers its own origins and its
    // own fields'. The table made of the list asks each record by
    // them whether it is its row ([`whole_rows_shape`]). Until 0.78
    // only a gather whose items might be whole rows of a file kept
    // them, and any other answered the union for every item (lang's
    // finding S8). Any other reduction keeps the union alone.
    let mut per_item: Option<Vec<Prov>> = matches!(call.name.as_str(), "@" | "rows").then(|| {
        // (each item's parts with it: a record assembled field by
        // field is told from a row read whole by them)
        caps.iter()
            .map(|c| crate::pipeline::effective_prov(host, c))
            .collect()
    });
    // The bare `@| #` folds the threads into a table, a row a thread
    // in their order: the table has a part for each row, and in it
    // one for each cell (the user's ruling of 2026-12-05, AS111). A
    // thread that stands on a node gives the row read whole. With an
    // option the table may pick, order or label, and it answers the
    // union, as it did.
    let per_row: Option<Vec<Prov>> = (call.name == "#" && call.args.is_empty()).then(|| {
        caps.iter()
            .map(|c| match &c.topic {
                Some(_) => c.prov.clone(),
                None => {
                    let at = host.origin_at(&c.ext);
                    Prov::read(at.position, at.command, Field::ALL)
                }
            })
            .collect()
    });
    outputs
        .into_iter()
        .map(|v| {
            let mut prov = Prov::leaf(
                inputs
                    .iter()
                    .position(|t| *t == v)
                    .map(|i| per_input[i].clone())
                    .unwrap_or_else(|| origins.clone()),
            );
            if let Value::List(l) = &v
                && per_item
                    .as_ref()
                    .is_some_and(|items| items.len() == l.len())
                && let Some(items) = per_item.take()
            {
                prov = Prov::list(items);
            }
            if let Value::Table(t) = &v
                && let Some(rows) = per_row.as_ref().filter(|rows| rows.len() == t.n_rows())
            {
                prov = Prov::list(rows.clone());
            }
            Thread::reduced(node.clone(), register.clone(), Some(v), prov)
        })
        .collect()
}

/// The one node every origin of a value names, if they name one: a
/// record read at a row, whichever commands read its fields.
fn one_position(origins: &Origins) -> Option<Position> {
    let first = origins.known.first()?.position;
    (origins.more == 0 && origins.positions().all(|p| p == first)).then_some(first)
}

/// The header a list of records takes from a file (spec: Tables,
/// rows and their header: "rows that are whole rows of one file with
/// a header of its own, a CSV or TSV mount, each record a row of the
/// file with exactly that row's fields, carry the file's header in
/// the file's order ... and a record written in the query or
/// projected from a row takes no header from the file"; the user's
/// ruling of 2026-11-29, relayed by lang: "Mend C in the next
/// bundle"). `None` for any other list: its table's columns are the
/// records' keys in order of first appearance.
///
/// The ruling of 2026-11-06 stands in it: a whole-row record leaves
/// an empty cell out, so the gathered rows of a file whose column is
/// empty throughout get that column back, null, and the file's
/// order. What it closes: the list asked the node THE THREAD STOOD
/// ON for a header, whatever made the records, so a literal at a
/// query's head took the lone mount's header (its thread stands on
/// the root), and a record projected from a row took every column
/// it had not asked for, null.
///
/// A record is its row where its origin is one node, a row of the
/// file, and its keys are that node's own properties in their order
/// (what `| %` answers there). The origins are the gather's, an item
/// each ([`may_be_whole_rows`]).
fn whole_rows_shape<H: Host>(host: &H, prov: &Prov, list: &Value) -> Option<Vec<String>> {
    let Value::List(items) = list else {
        return None;
    };
    if items.is_empty() {
        return None;
    }
    if prov.parts.len() != items.len() {
        // The list did not come straight from its gather (a slice
        // of it, a subcontext's answer, a regula recalled), and
        // what is left is where its values were read, the first
        // few by name. A list with no origin, a literal, takes no
        // header. One read at rows of one file takes that file's
        // where its records' keys are all names of it, as every
        // list did before: so the gathered rows keep their header
        // through a slice, and a record PROJECTED from a row and
        // then sliced keeps the fault this mend closes on the
        // straight way.
        let mut shape: Option<Vec<String>> = None;
        let mut rows: Vec<Vec<String>> = Vec::new();
        for origin in &prov.origins.known {
            let row = host.ext_at(origin.position.into());
            let columns = host.row_shape(&row)?;
            match &shape {
                None => shape = Some(columns),
                Some(first) if *first == columns => {}
                Some(_) => return None,
            }
            rows.push(host.property_names_of(&row));
        }
        // A record of such a list is a row where its keys are the
        // own properties, in their order, of one of the rows the
        // list was read at. A record assembled from a row's fields
        // carries the row's origin too since 0.78 (it had none, and
        // so fell out here), and is no row: `/row[1] | @(%(::a;
        // ::c)) | #` takes no header from the file. Past the bound
        // the rows are not all known by name, and a record is taken
        // for one where its keys are columns of the file in the
        // file's order, as every record was before.
        let columns = shape.as_ref()?;
        for item in items.iter() {
            let Value::Record(record) = item else {
                continue;
            };
            let is_a_known_row = rows.iter().any(|own| {
                own.len() == record.len() && own.iter().zip(record.iter()).all(|(n, (k, _))| n == k)
            });
            if is_a_known_row {
                continue;
            }
            let mut left = columns.iter();
            let in_the_files_order = record.iter().all(|(k, _)| left.any(|c| c == k));
            if prov.origins.more == 0 || !in_the_files_order {
                return None;
            }
        }
        return shape;
    }
    let mut shape: Option<Vec<String>> = None;
    for (item, (_, part)) in items.iter().zip(prov.parts.iter()) {
        let Value::Record(record) = item else {
            return None;
        };
        // A record assembled field by field, `%(::a; ::c)` or `%(x =
        // ::a)`, keeps a part per field and is no whole row, whatever
        // its keys: a row read whole (`| %`) is one value with one
        // origin. (Until 0.78 the short spelling had no origins at
        // all, which is what told it from a row here.)
        if !part.parts.is_empty() {
            return None;
        }
        let row = host.ext_at(one_position(&part.origins)?.into());
        let columns = host.row_shape(&row)?;
        match &shape {
            None => shape = Some(columns),
            Some(first) if *first == columns => {}
            Some(_) => return None,
        }
        let own = host.property_names_of(&row);
        if own.len() != record.len() || !own.iter().zip(record.iter()).all(|(n, (k, _))| n == k) {
            return None;
        }
    }
    shape
}

/// Whether the gather (`@| @`) over these topics is the list of
/// them as they stand: no thread, or one thread whose topic has no
/// row reading and is not null. Several threads are their list by
/// the stream's own reading.
fn gathers_as_items(topics: &[Value]) -> bool {
    match topics {
        [] => true,
        [Value::Null | Value::Table(_) | Value::Foreign(_)] => false,
        // a record of columns reads as its rows; any other record
        // is an item
        [Value::Record(fields)] => {
            fields.is_empty() || !fields.iter().all(|(_, v)| matches!(v, Value::List(_)))
        }
        [_] => true,
        _ => false,
    }
}

/// One folding regula's slot of a partition: its value, its name,
/// the members' origins for it.
pub(crate) type FoldSlot = (Value, Option<String>, Origins);

/// The context partitioned by the value the selector's regulae
/// recall on each thread — by the tuple of the values when it names
/// several — in first-appearance order: a node by its identity, any
/// other value by equality, null one group of its own. Per partition
/// its slots (in selector order) and its members' positions in
/// `caps`. None when an ordinal past the capsa is refused.
pub(crate) fn partition_by<H: Host>(
    regs: &[RegRef],
    caps: &[Thread<H::Ext>],
    host: &H,
) -> Option<Vec<(Vec<FoldSlot>, Vec<usize>)>> {
    /// One slot of the partition key: a node by identity, a value
    /// by its sort key.
    #[derive(Hash, PartialEq, Eq)]
    enum FoldKey {
        Node(u64),
        Value(crate::value::SortKey),
    }
    let scale = |e: &str| host.scale_of(e);
    let mut groups: Vec<(Vec<FoldSlot>, Vec<usize>)> = Vec::new();
    let mut by_key: HashMap<Vec<FoldKey>, usize> = HashMap::new();
    for (ci, c) in caps.iter().enumerate() {
        let mut key = Vec::with_capacity(regs.len());
        let mut slots: Vec<FoldSlot> = Vec::with_capacity(regs.len());
        for reg in regs {
            let index = crate::pipeline::register::fold_index(&c.register, reg);
            if matches!(reg, RegRef::Top | RegRef::Index(_) | RegRef::Back(_)) && index.is_none() {
                record_refusal(format!(
                    "no regula has the ordinal '{}': the capsa holds {} regulae",
                    crate::syntax::unparse::fold_selector(std::slice::from_ref(reg)),
                    c.register.len()
                ));
                return None;
            }
            let name = index.and_then(|i| c.register[i].name.clone());
            let value = index.map_or(Value::Null, |i| c.register[i].value.clone());
            let origins = index
                .map(|i| c.register[i].prov.origins.clone())
                .unwrap_or_default();
            key.push(match &value {
                Value::Node(n) => FoldKey::Node(n.id),
                v => FoldKey::Value(v.sort_key_with(&scale)),
            });
            slots.push((value, name, origins));
        }
        let slot = *by_key.entry(key).or_insert(groups.len());
        if slot == groups.len() {
            groups.push((slots, Vec::new()));
        } else {
            for (held, (_, _, origins)) in groups[slot].0.iter_mut().zip(slots) {
                held.2.union(&origins);
            }
        }
        groups[slot].1.push(ci);
    }
    Some(groups)
}

/// The fold by a regula (spec: The Pipeline, the fold by a regula):
/// the context partitioned by the value the selector recalls on each
/// thread — by the tuple of the values when the selector names
/// several — in first-appearance order (`partition_by`); the command
/// run per partition exactly as `@|` runs it over the whole context;
/// the folding regulae staying where they were pushed, holding the
/// group's values with the members' origins for them (deduplicated),
/// and an answer standing on the node when a regula holds one (the
/// last such in the selector). An ordinal past the capsa is refused.
///
/// Nothing is pushed on the folded thread (ruling 2026-11-10). The
/// regulae were pushed again on top of each answer, from the days a
/// folded thread kept the context's common prefix and would have
/// lost a key pushed after a per-row regula; a reduction keeps what
/// its inputs share, the key among it, so the push doubled it:
/// `| .g | .h(5) @|{.g} count | @.` answered `@(1; 5; 1)`, and the
/// count of regulae was no longer the text's.
pub(crate) fn fold_command<H: Host>(
    regs: &[RegRef],
    command: &Command,
    mode: PipeMode,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    let Some(groups) = partition_by(regs, &caps, host) else {
        return Vec::new();
    };
    let mut pool: Vec<Option<Thread<H::Ext>>> = caps.into_iter().map(Some).collect();
    let mut out = Vec::new();
    let partitions = groups.len();
    for (k, (slots, members)) in groups.into_iter().enumerate() {
        let mut members: Vec<Thread<H::Ext>> = members
            .into_iter()
            .map(|i| pool[i].take().expect("each member in one partition"))
            .collect();
        // Every member holds the group's value in its folding regula,
        // with the members' origins for it: the values are one key
        // (the partition's equality), and written alike they are one
        // regula to the reduction that keeps what its inputs share.
        for m in &mut members {
            for (r, (value, _, origins)) in regs.iter().zip(&slots) {
                if let Some(i) = crate::pipeline::register::recall_index(&m.register, r) {
                    m.register[i].value = value.clone();
                    m.register[i].prov = Prov::leaf(origins.clone());
                }
            }
        }
        // the group's ordinal, for `$THREAD` in a reducing command,
        // and the number of groups it runs up to, for `$NTHREADS`
        let before = crate::pipeline::with_run(|s| {
            (
                s.fold_ordinal.replace(k + 1),
                s.fold_count.replace(partitions),
            )
        });
        let mut folded = apply_command_in(command, mode, members, host, trace, outer);
        crate::pipeline::with_run(|s| (s.fold_ordinal, s.fold_count) = before);
        let node = slots.iter().rev().find_map(|(v, _, _)| match v {
            Value::Node(n) => Some(crate::NodeId(n.id)),
            _ => None,
        });
        if let Some(id) = node {
            for t in &mut folded {
                t.ext = host.ext_at(id);
            }
        }
        out.extend(folded);
    }
    out
}

/// The regulae every thread of the context shares — the first
/// thread's register, kept where each other thread pushed the same
/// name with an equal value. One thread shares its whole register;
/// none share nothing.
pub(crate) fn shared_register<X: Attachment>(caps: &[Thread<X>]) -> Vec<Reg> {
    let Some((first, rest)) = caps.split_first() else {
        // no thread: inside a body, the capsa of the thread the body
        // started from; at the top of a query, none
        return crate::pipeline::run::starting_capsa().unwrap_or_default();
    };
    let shared = |r: &Reg| {
        rest.iter().all(|c| {
            c.register
                .iter()
                .any(|q| q.name == r.name && q.value == r.value)
        })
    };
    // the names left behind, for the reason a later read of one
    // gives (UNBOUND_REGULA: "the threads did not share '.a'")
    crate::value::ambient::regulae_unshared(
        first
            .register
            .iter()
            .filter(|r| !shared(r))
            .filter_map(|r| r.name.clone()),
    );
    first
        .register
        .iter()
        .filter(|r| shared(r))
        .cloned()
        .collect()
}

/// The seed of a body fed by the aggregation pipe: the context as a
/// whole — its topic the list of the peers' topics (a node standing
/// by its name), its provenance theirs, its register the shared
/// regulae, standing on the first thread's node (the root when there
/// is none).
pub(crate) fn seed_capsa<H: Host>(caps: &[Thread<H::Ext>], host: &H) -> Thread<H::Ext> {
    let (topics, provs): (Vec<Value>, Vec<Prov>) = caps
        .iter()
        .map(|c| match &c.topic {
            Some(t) => (t.clone(), c.prov.clone()),
            None => (
                crate::pipeline::effective_topic(c, host),
                host.prov_at(&c.ext),
            ),
        })
        .unzip();
    Thread::<H::Ext> {
        prov: Prov::list(provs),
        register: shared_register(caps),
        topic: Some(Value::list(topics)),
        members: crate::thread::Members::None,
        captured: None,
        ext: caps
            .first()
            .map_or_else(|| host.root_ext(), |c| c.ext.bare()),
    }
}

/// Apply a keyed aggregate: reorder or filter the threads by keys
/// evaluated per thread against its node, preserving nodes,
/// registers, and topics. Sorting is stable; a composite key
/// compares lexicographically; a null key sorts like empty text
/// (consistent with `Value::compare` everywhere else).
pub(crate) fn keyed_agg<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    // a rank over values from a withheld property would reveal them
    // by who stands where (spec: omitted data)
    if caps.iter().any(|c| c.prov.origins.omitted) {
        crate::value::ambient::refuse_omitted();
        return Vec::new();
    }
    // `top` / `bottom` carry their count — or a rank band, `top(11..20;
    // ::key)`, `top(-10; ::key)` from the far end — as a leading literal.
    let (count, key_args): (Option<&Arg>, &[Arg]) = match call.args.split_first() {
        Some((sel @ (Arg::Lit(Value::Int(_)) | Arg::Range(_, _)), rest))
            if matches!(call.name.as_str(), "top" | "bottom") =>
        {
            (Some(sel), rest)
        }
        _ => (None, &call.args),
    };
    // A key written with a glued minus (`-::fare`, `Operand::Desc`)
    // descends on that key alone, whatever its type; under `--desc`
    // (sort_by) such a key ascends. The key itself is the inner
    // projection.
    let desc_all = call.name == "sort_by" && stdlib::desc_flag(call);
    let dirs: Vec<bool> = key_args
        .iter()
        .filter_map(|a| match a {
            Arg::Expr(e) => Some(matches!(e, Operand::Desc(_)) != desc_all),
            Arg::Lit(Value::Quarq(_)) => Some(desc_all),
            _ => None,
        })
        .collect();
    // a quarq written as a key (`sort_by(q(::fare))`) is applied on
    // the thread, as `sort_by(&$.key)` splices a held one; a bare
    // register is its value (spec: Quarqs)
    let key_of = |c: &Thread<H::Ext>, i: usize| -> Vec<Value> {
        let scope = c.scope_at(i + 1, peers, outer);
        key_args
            .iter()
            .filter_map(|a| match a {
                Arg::Hole(_) => None,
                Arg::Expr(e) => {
                    let inner = match e {
                        Operand::Desc(inner) => inner.as_ref(),
                        other => other,
                    };
                    let v = operand_scalar(host, &c.ext, inner, trace, scope);
                    Some(if matches!(inner, Operand::Lit(Value::Quarq(_))) {
                        crate::pipeline::operand::apply_held(host, &c.ext, v, trace, scope)
                    } else {
                        v
                    })
                }
                Arg::Lit(Value::Quarq(q)) => {
                    let held = q
                        .projector
                        .as_deref()
                        .cloned()
                        .unwrap_or_else(|| Value::Quarq(q.clone()));
                    Some(crate::pipeline::operand::apply_held(
                        host, &c.ext, held, trace, scope,
                    ))
                }
                Arg::Lit(_)
                | Arg::Key(_)
                | Arg::Range(_, _)
                | Arg::Named { .. }
                | Arg::Opt { .. }
                | Arg::Pairs { .. } => None,
            })
            .collect()
    };
    // `--locale=tag`: text keys under that locale's collation;
    // without it under the output locale's, as the bare `sort`
    // (rulings 2026-11-11); `--locale=C` by code point; every other
    // key as it compares anywhere
    let collate = stdlib::keyed_text_order(call);

    // A missing key does not compete — the ordering counterpart of
    // the numeric aggregates skipping non-numeric values. Extremes
    // and top/bottom exclude null-keyed threads; sort_by keeps them,
    // last; unique_by treats null as its own group.
    // One table under a keyed aggregate ranks its ROWS (spec: The
    // Table): each row is keyed as the cursor record (`:Age` its
    // cell, as the predicate reads it), and the rows that come out
    // answer as a table under the same header on the same thread.
    if caps.len() == 1 && matches!(caps[0].topic, Some(Value::Table(_))) {
        let mut caps = caps;
        let mut c = caps.pop().unwrap();
        let t: crate::Table = match c.topic.take() {
            Some(Value::Table(t)) => (*t).clone(),
            _ => unreachable!(),
        };
        // `sort_by(:::index)` keys the rows by their labels: the
        // index column stands for the descriptor; a table without an
        // index refuses, naming the switch (and the `| #` that drops
        // an index on the way)
        let names_index = call.args.iter().any(|a| {
            matches!(a, Arg::Expr(Operand::Rel {
                steps,
                projection: Some(Projection::AdapterMeta(k)),
                anchor: Anchor::Current,
            }) if steps.is_empty() && k == "index")
        });
        if names_index && t.index == 0 {
            crate::pipeline::record_refusal(format!(
                "{}(:::index) orders the rows by their labels, and the table has no index: \
                 declare one with '#(-i=:col)' (a '| #' on the way drops it)",
                call.name
            ));
            return Vec::new();
        }
        let call_by_label: Option<FnCall> = (t.index > 0).then(|| {
            let mut call = call.clone();
            let mut args = Vec::with_capacity(call.args.len() + t.index);
            for a in call.args.drain(..) {
                if let Arg::Expr(Operand::Rel {
                    steps,
                    projection: Some(Projection::AdapterMeta(k)),
                    anchor: Anchor::Current,
                }) = &a
                    && steps.is_empty()
                    && k == "index"
                {
                    // every level of the index, outer first
                    for j in 0..t.index {
                        args.push(Arg::Expr(Operand::Field {
                            base: Box::new(Operand::Topic),
                            name: t.column_name(j),
                            bare: true,
                        }));
                    }
                } else {
                    args.push(a);
                }
            }
            call.args = args;
            call
        });
        let call = call_by_label.as_ref().unwrap_or(call);
        let probes: Vec<Thread<H::Ext>> = t
            .rows()
            .map(|row| {
                let mut probe = c.clone();
                probe.topic = Some(Value::Record(match &t.header {
                    Some(h) => h.iter().cloned().zip(row.iter()).collect(),
                    None => row
                        .iter()
                        .enumerate()
                        .map(|(j, v)| ((j + 1).to_string(), v))
                        .collect(),
                }));
                probe
            })
            .collect();
        // the rows stand as records here too: a key naming a column
        // the table lacks is refused, as after the plain pipe
        // (ruling 2026-11-11; lang's finding on the candidate: `@|
        // sort_by(:nosuch)` left the order unchanged and said nothing)
        let columns: Vec<String> = match &t.header {
            Some(h) => h.clone(),
            None => (1..=t.width()).map(|j| j.to_string()).collect(),
        };
        let kept = crate::pipeline::run::with_table_kinds(&t, || {
            crate::pipeline::run::with_table_rows(columns, t.header.is_some(), || {
                keyed_agg(call, probes, host, trace, outer, peers)
            })
        });
        let rows: Vec<Vec<Value>> = kept
            .into_iter()
            .map(|p| match p.topic {
                Some(Value::Record(fields)) => fields.into_iter().map(|(_, v)| v).collect(),
                _ => Vec::new(),
            })
            .collect();
        c.topic = Some(Value::table(t.keep_rows(rows)));
        return vec![c];
    }

    let keyed: Vec<(Vec<Value>, Thread<H::Ext>)> = caps
        .into_iter()
        .enumerate()
        .map(|(i, c)| (key_of(&c, i), c))
        .collect();
    rank_keyed(call, count, keyed, &dirs, collate.as_deref(), &|v| {
        v.sort_key_with(&|e| host.scale_of(e))
    })
    .into_iter()
    .map(|(_, c)| c)
    .collect()
}

/// The keyed items ranked as the command ranks them — `sort_by`
/// (nulls last, then NaNs, then the keys in their directions),
/// `top`/`bottom` (the span of the ranked, nulls and NaNs out),
/// `unique_by` (the first of each key), `min_by`/`max_by` (every
/// item of the extreme key) — one logic for a context's threads and
/// for a table's rows ranked by their columns (the columnar round).
///
/// Two keys compare key by key in the directions `dirs` gives, as
/// the bare `sort` compares its values: the standard value
/// comparison, and two texts that have no reading under `collate`
/// where the call or the output locale names an order — numbers,
/// dates, quantities and text that reads as one keep their magnitude
/// order whatever the locale. Each key is read ONCE into the
/// form it orders by. Read at every comparison, a text was tried as
/// a number, a quantity, a span and an instant twice per comparison,
/// n log n times over: `sort_by(::route)` over a million rows took
/// 17 s, `top(3; ::ms)` 4.5 s, most of it there.
fn rank_keyed<T>(
    call: &FnCall,
    count: Option<&Arg>,
    mut keyed: Vec<(Vec<Value>, T)>,
    dirs: &[bool],
    collate: Option<&dyn Fn(&str, &str) -> Ordering>,
    sort_key: &dyn Fn(&Value) -> SortKey,
) -> Vec<(Vec<Value>, T)> {
    let has_null = |k: &[Value]| k.iter().any(|v| matches!(v, Value::Null));
    let has_nan = |k: &[Value]| k.iter().any(stdlib::is_nan);
    // First thread per distinct key, in original order.
    if call.name == "unique_by" {
        let mut seen: HashSet<Vec<SortKey>> = HashSet::new();
        keyed.retain(|(k, _)| {
            let hashed: Vec<SortKey> = k.iter().map(|v| sort_key(v)).collect();
            seen.insert(hashed)
        });
        return keyed;
    }
    if !matches!(
        call.name.as_str(),
        "sort_by" | "top" | "bottom" | "min_by" | "max_by"
    ) {
        return keyed;
    }
    /// A keyed item with the forms its keys order by.
    type Ranked<T> = (Vec<Value>, Vec<SortKey>, T);
    let compare = |a: (&[Value], &[SortKey]), b: (&[Value], &[SortKey])| -> Ordering {
        (a.0.iter().zip(a.1))
            .zip(b.0.iter().zip(b.1))
            .zip(dirs.iter())
            .map(|(((x, kx), (y, ky)), down)| {
                let o = match (collate, x, y, kx, ky) {
                    (Some(c), Value::Str(x), Value::Str(y), SortKey::Text(_), SortKey::Text(_)) => {
                        c(x, y)
                    }
                    _ => kx.cmp_key(ky),
                };
                if *down { o.reverse() } else { o }
            })
            .find(|o| *o != Ordering::Equal)
            .unwrap_or(Ordering::Equal)
    };
    fn of<T>(r: &Ranked<T>) -> (&[Value], &[SortKey]) {
        (&r.0, &r.1)
    }
    let mut ranked: Vec<Ranked<T>> = keyed
        .into_iter()
        .map(|(k, x)| {
            let forms = k.iter().map(|v| sort_key(v)).collect();
            (k, forms, x)
        })
        .collect();
    match call.name.as_str() {
        // A null key sorts last, and a NaN key after every number
        // whichever way the key runs (`-$_` of NaN is NaN); `--desc`
        // (`-d`) flips the whole key list, a unary minus one key.
        "sort_by" => {
            ranked.sort_by(|a, b| {
                has_null(&a.0)
                    .cmp(&has_null(&b.0))
                    .then_with(|| has_nan(&a.0).cmp(&has_nan(&b.0)))
                    .then_with(|| compare(of(a), of(b)))
            });
        }
        // Descending / ascending, stable, truncated to the count. A
        // null or NaN key is never ranked.
        "top" | "bottom" => {
            ranked.retain(|r| !has_null(&r.0) && !has_nan(&r.0));
            if call.name == "top" {
                ranked.sort_by(|a, b| compare(of(b), of(a)));
            } else {
                ranked.sort_by(|a, b| compare(of(a), of(b)));
            }
            let (s, e) = stdlib::rank_span(count, ranked.len(), false).unwrap_or((0, 0));
            ranked.truncate(e);
            ranked.drain(..s);
        }
        // Every thread achieving the extreme key (ties included); a
        // null or NaN key is never an extreme.
        _ => {
            ranked.retain(|r| !has_null(&r.0) && !has_nan(&r.0));
            let want = if call.name == "min_by" {
                Ordering::Less
            } else {
                Ordering::Greater
            };
            // the first of the extreme keys: a later one takes its
            // place only when it is strictly beyond it
            let mut extreme = 0;
            for i in 1..ranked.len() {
                if compare(of(&ranked[i]), of(&ranked[extreme])) == want {
                    extreme = i;
                }
            }
            if let Some((values, forms)) = ranked.get(extreme).map(|r| (r.0.clone(), r.1.clone())) {
                ranked.retain(|r| compare(of(r), (&values, &forms)) == Ordering::Equal);
            }
        }
    }
    ranked.into_iter().map(|(k, _, x)| (k, x)).collect()
}

/// `exchange(RATES[; TARGET])` — the currency conversion (spec: The
/// exchange). `apply_command`'s arm: the rates are an expression
/// (a register, a record literal) evaluated per thread.
pub(crate) fn exchange_command<H: Host>(
    call: &FnCall,
    caps: Vec<Thread<H::Ext>>,
    host: &H,
    trace: &H::Trace,
    outer: Option<&Scope<'_, H::Ext>>,
    peers: Option<&Peers<H::Ext>>,
) -> Vec<Thread<H::Ext>> {
    caps.into_iter()
        .enumerate()
        .map(|(at, mut c)| {
            let topic = c.topic.take().unwrap_or(Value::Null);
            let scope = c.scope_at(at + 1, peers, outer);
            let arg = |n: usize| -> Option<Value> {
                match call.args.get(n) {
                    Some(Arg::Lit(v)) => Some(v.clone()),
                    Some(Arg::Expr(e)) => Some(operand_scalar(host, &c.ext, e, trace, scope)),
                    _ => None,
                }
            };
            let rates = arg(0).unwrap_or(Value::Null);
            let target = arg(1).map(|v| v.to_string());
            let v =
                match crate::value::quantity::exchange(&topic, &rates, target.as_deref(), &|e| {
                    host.scale_of(e)
                }) {
                    Ok(v) => v,
                    Err(why) => {
                        record_refusal(why);
                        Value::Null
                    }
                };
            c.prov = c.prov.flat();
            c.topic = Some(v);
            c
        })
        .collect()
}

/// The settings a `session(…)` call carries: the option names with
/// their literal values (none for `session` alone).
pub(crate) fn session_settings(call: &FnCall) -> Vec<(String, Value)> {
    call.args
        .iter()
        .filter_map(|a| match a {
            Arg::Opt {
                name,
                value: Some(Operand::Lit(v)),
            } => Some((name.clone(), v.clone())),
            Arg::Opt { name, value: None } => Some((name.clone(), Value::Null)),
            _ => None,
        })
        .collect()
}

/// The options a document table applied as it was read, taken off
/// the call before the table command runs on the result: `--null`,
/// `--locale`, and the title rules (a second title pass would find
/// the units gone and say so).
fn without_read_options(call: &FnCall) -> FnCall {
    FnCall {
        args: call
            .args
            .iter()
            .filter(|a| !matches!(a, Arg::Opt { name, .. } if is_read_option(name)))
            .cloned()
            .collect(),
        ..call.clone()
    }
}

/// Whether a `#` option is applied as a document table is read.
fn is_read_option(name: &str) -> bool {
    let (base, _) = crate::syntax::parser::split_option_scope(name);
    matches!(
        base,
        "--null"
            | "--locale"
            | "--sci"
            | "--autounits"
            | "--autounit"
            | "--slugs"
            | "--units"
            | "--unit"
    )
}

/// The reading options of `| #` on a node: `--null=@("—"; "n/a")`
/// (a list or one text) replaces the document table's default
/// vocabulary, `--locale=de` names the number convention, `-i`
/// given (even empty) turns the row-header index rule off so the
/// option decides; `--width` is refused, a node having its rows.
fn table_read_options(
    call: &crate::syntax::ast::FnCall,
) -> Result<crate::graph::tabula::ReadOptions, String> {
    use crate::syntax::ast::{Arg, Operand};
    let mut opts = crate::graph::tabula::ReadOptions::default();
    for arg in &call.args {
        // the width rides as the call's one literal
        if let Arg::Lit(Value::Int(_)) = arg {
            return Err(
                "#(--width=n) lays a stream of values in rows; a table node has its rows"
                    .to_string(),
            );
        }
        let Arg::Opt { name, value } = arg else {
            continue;
        };
        match name.as_str() {
            "--width" | "-w" => {
                return Err(
                    "#(--width=n) lays a stream of values in rows; a table node has its rows"
                        .to_string(),
                );
            }
            "--null" => {
                opts.nulls = match value {
                    Some(Operand::Lit(Value::List(items))) => {
                        items.iter().map(|v| v.to_string()).collect()
                    }
                    Some(Operand::Lit(Value::Str(s))) => vec![s.clone()],
                    Some(Operand::Lit(Value::Null)) | None => Vec::new(),
                    Some(other) => {
                        return Err(format!(
                            "#(--null=…) takes the cell texts read as null, a list: \
                             '#(--null=@(\"—\"; \"n/a\"))', not {}",
                            crate::syntax::unparse::operand(other)
                        ));
                    }
                };
            }
            "--locale" => {
                let tag = match value {
                    Some(Operand::Lit(Value::Str(s))) => s.clone(),
                    Some(other) => crate::syntax::unparse::operand(other),
                    None => String::new(),
                };
                opts.locale = Some(
                    crate::value::number::locale_convention(&tag).ok_or_else(|| {
                        format!(
                            "#(--locale={tag}): no number conventions for that locale (carried: {})",
                            crate::value::locale::SHIPPED.join(", ")
                        )
                    })?,
                );
            }
            "--index" | "-i" => opts.th_index = false,
            // `--sci`: the scientific reading of the cells
            "--sci" => opts.sci = true,
            // `--autounits` every column, `--autounit=:col…` the named
            "--autounits" => opts.autounits = Some(Vec::new()),
            "--autounit" => {
                let names: Vec<String> = match value {
                    Some(Operand::Lit(Value::List(items))) => items
                        .iter()
                        .map(|v| match v {
                            Value::Projection { key, .. } => key.to_string(),
                            other => other.to_string(),
                        })
                        .collect(),
                    Some(Operand::Lit(Value::Projection { key, .. })) => vec![key.to_string()],
                    Some(Operand::Lit(Value::Str(s))) => vec![s.clone()],
                    _ => Vec::new(),
                };
                let have = opts.autounits.get_or_insert_with(Vec::new);
                if have.is_empty() && !names.is_empty() {
                    *have = names;
                } else {
                    have.extend(names);
                }
            }
            "--slugs" => {
                opts.slugs = Some(match value {
                    Some(Operand::Lit(Value::Str(sep))) if !sep.is_empty() => sep.clone(),
                    _ => "_".to_string(),
                });
            }
            _ => {}
        }
    }
    // the column-scoped options and the word dictionary (the
    // header-units round)
    opts.scopes = stdlib::read_scopes(call)?;
    Ok(opts)
}
