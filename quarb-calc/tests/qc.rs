//! `qc` is `qua` after the expression head: the same bytes for the
//! same query, the `=` accepted and not required, and a query that
//! needs a source refused by name.
use std::process::Command;

fn qc(args: &[&str]) -> (bool, String) {
    qc_in(args, None)
}

/// `qc` with `input` on its standard input (`None`: the null
/// device, an empty pipe — a terminal cannot be had under a test).
fn qc_in(args: &[&str], input: Option<&str>) -> (bool, String) {
    use std::io::Write;
    use std::process::Stdio;
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_qc"));
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("qc runs");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input.unwrap_or("").as_bytes())
        .expect("writes");
    let out = child.wait_with_output().expect("qc runs");
    let text = if out.status.success() {
        String::from_utf8_lossy(&out.stdout).into_owned()
    } else {
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    (out.status.success(), text)
}

#[test]
fn the_head_is_accepted_and_not_required() {
    assert_eq!(qc(&["= @(1; 2) ++ 3"]), (true, "@(1; 2; 3)\n".to_string()));
    assert_eq!(qc(&["@(1; 2) ++ 3"]), (true, "@(1; 2; 3)\n".to_string()));
    assert_eq!(qc(&["2 + 3 * 4"]), (true, "14\n".to_string()));
    // Unquoted: the arguments are joined with spaces, and a leading
    // negative number is a value, not an option.
    assert_eq!(qc(&["3", "+", "5"]), (true, "8\n".to_string()));
    assert_eq!(qc(&["-3", "+", "5"]), (true, "2\n".to_string()));
    assert_eq!(qc(&["=", "2", "*", "-4"]), (true, "-8\n".to_string()));
    assert_eq!(
        qc(&["@(1; 2)", "++", "3"]),
        (true, "@(1; 2; 3)\n".to_string())
    );
    assert_eq!(
        qc(&["#(@(title; year); %(\"Hamlet\"; 1603); %(\"Anna Karenina\"; \"1877\")) | type"]),
        (true, "@(\"text\"; \"int\")\n".to_string())
    );
}

#[test]
fn the_output_forms_are_quas() {
    assert_eq!(
        qc(&["--json", "= @(1; 2)"]),
        (true, "[[1, 2]]\n".to_string())
    );
    assert_eq!(
        qc(&["--csv", "= #(@(a; b); %(1; 2))"]),
        (true, "a,b\n1,2\n".to_string())
    );
    let (ok, text) = qc(&["--pretty", "= #(@(a; b); %(1; 2))"]);
    assert!(ok && text.contains('a') && text.contains('1'), "{text}");
}

#[test]
fn a_source_is_refused_by_name() {
    // A file on disk among the arguments of a query that does not
    // parse is named as the source the calculator does not take; a
    // word that is no file is just part of the expression.
    let (ok, text) = qc(&["= 1", "Cargo.toml"]);
    assert!(
        !ok && text.contains("takes no input") && text.contains("'Cargo.toml'"),
        "{text}"
    );
    let (ok, text) = qc(&["= 1", "data.json"]);
    assert!(!ok && text.contains("parse error"), "{text}");
    let (ok, text) = qc(&["/rows/*::x"]);
    assert!(
        !ok && text.contains("reads a document") && text.contains("'/rows/*::x'"),
        "{text}"
    );
    let (ok, text) = qc(&["= (/rows/*::x) | count"]);
    assert!(!ok && text.contains("reads a document"), "{text}");
    let (ok, text) = qc(&["= 1 +"]);
    assert!(!ok && text.contains("parse error"), "{text}");
}

/// The pipe is the topic: read whole, as one text, never parsed;
/// `-l` is one thread per line; a body opening with a pipe pipes
/// from the topic.
#[test]
fn the_pipe_is_the_topic() {
    // The whole text, final newline included.
    assert_eq!(
        qc_in(&["$_"], Some("hello\n")),
        (true, "hello\n\n".to_string())
    );
    assert_eq!(
        qc_in(&["$_ | wc"], Some("a b\nc\n")),
        (true, "3\n".to_string())
    );
    // Never parsed: a JSON document is text here.
    assert_eq!(
        qc_in(&["$_ | wc"], Some("{\"a\": 1}\n")),
        (true, "2\n".to_string())
    );
    // An empty pipe is the empty text; no pipe at all is not had under a test.
    assert_eq!(qc_in(&["$_"], None), (true, "\n".to_string()));
    // -l: one thread per line, the final newline closing the last
    // line, a blank line a thread with the empty text.
    assert_eq!(
        qc_in(&["-l", "$_ * 2"], Some("1\n2\n3\n")),
        (true, "2\n4\n6\n".to_string())
    );
    assert_eq!(
        qc_in(&["-l", "@| count"], Some("a\n\nb\n")),
        (true, "3\n".to_string())
    );
    assert_eq!(
        qc_in(&["-l", "@| count"], Some("a\nb")),
        (true, "2\n".to_string())
    );
    assert_eq!(
        qc_in(&["-l", "@| sum"], Some("1\n2\n3\n4\n5\n")),
        (true, "15\n".to_string())
    );
    assert_eq!(
        qc_in(&["-l", "upper"], Some("a\nb\n")),
        (true, "A\nB\n".to_string())
    );
    // The flag is sugar for `$_ | lines |` at the head.
    assert_eq!(
        qc_in(&["$_ | lines @| count"], Some("a\nb\n")),
        (true, "2\n".to_string())
    );
    assert_eq!(
        qc_in(&["--expand", "-l", "| upper"], None),
        (true, "= $_ | lines | upper\n".to_string())
    );
    // A body opening with a pipe stands for `$_ | …`.
    assert_eq!(
        qc_in(&["| words @| count"], Some("a b c\n")),
        (true, "3\n".to_string())
    );
    assert_eq!(
        qc_in(&["-l", "| upper"], Some("a\nb\n")),
        (true, "A\nB\n".to_string())
    );
    assert_eq!(
        qc_in(&["--expand", "| upper"], None),
        (true, "= $_ | upper\n".to_string())
    );
}

#[test]
fn nan_orders_after_every_number() {
    // The spec: NaN orders after every other number, ascending and
    // descending alike, and is never an extreme.
    assert_eq!(qc(&["@(3; 0 div 0; 1) | ... @| sort"]).1, "1\n3\nnan\n");
    assert_eq!(
        qc(&["@(3; 0 div 0; 1) | ... @| sort_by(-$_)"]).1,
        "3\n1\nnan\n"
    );
    assert_eq!(
        qc(&["@(3; 0 div 0; 1) | ... @| sort_by($_)"]).1,
        "1\n3\nnan\n"
    );
    assert_eq!(qc(&["@(3; 0 div 0; 1) | ... @| top(2; $_)"]).1, "3\n1\n");
    assert_eq!(qc(&["@(3; 0 div 0; 1) | ... @| bottom(2; $_)"]).1, "1\n3\n");
    assert_eq!(qc(&["@(3; 0 div 0; 1) | ... @| max"]).1, "3\n");
    assert_eq!(qc(&["@(3; 0 div 0; 1) | ... @| min"]).1, "1\n");
    assert_eq!(qc(&["@(3; 0 div 0; 1) | ... @| max_by($_)"]).1, "3\n");
    // Equality still drops it, as the spec says.
    assert_eq!(
        qc(&["@(3; 0 div 0; 1) | ... | [$_ = $_] @| count"]).1,
        "2\n"
    );
}

#[test]
fn a_command_of_the_graphs_layer_is_refused_by_name() {
    // The registry tags `link` as the graph's: it reads a node.
    let (ok, text) = qc(&["1 | link"]);
    assert!(!ok, "{text}");
    assert!(
        text.contains("names a node") && text.contains("`link`"),
        "{text}"
    );
    // A value command with a node fallback stays the calculator's.
    assert_eq!(qc(&["%(a = 1) | json"]).1, "{\"a\": 1}\n");
}

#[test]
fn the_head_may_open_the_root_thread_as_in_qua() {
    // draft 171: `= cmd` and `^ | cmd` open the root thread with no
    // topic; a leading pipe with nothing piped is the fragment qua
    // refuses (the harness pipes an empty stdin)
    let fib = "@(0; 1; 1; 2; 3; 5; 8; 13; 21; 34; 55; 89)\n".to_string();
    assert_eq!(
        qc(&["= .f(0) | .f(1) | .f($. + $..){10} | @."]),
        (true, fib.clone())
    );
    assert_eq!(
        qc(&["^ | .f(0) | .f(1) | .f($. + $..){10} | @."]),
        (true, fib)
    );
    let (ok, e) = qc(&["| .f(0) | .f(1) | @."]);
    assert!(!ok && e.contains("nothing is piped"), "{e}");
    let (ok, e) = qc(&["= | .f(0) | @."]);
    assert!(!ok && e.contains("nothing is piped"), "{e}");
    // with text piped, a leading pipe continues it as before
    assert_eq!(
        qc_in(&["| words @| count"], Some("a b c\n")),
        (true, "3\n".to_string())
    );
}

#[test]
fn the_quantifier_bound_option_reaches_the_calculator() {
    let logistic = "= 0.5 | .x | .x(3.7 * $.x * (1 - $.x))";
    let (ok, e) = qc(&[&format!("{logistic}{{1;}} | @. | count")]);
    assert!(
        !ok && e.contains("still moving at the quantifier bound (32)"),
        "{e}"
    );
    let (ok, e) = qc(&[
        "--quantifier-bound",
        "40",
        &format!("{logistic}{{1;}} | @. | count"),
    ]);
    assert!(!ok && e.contains("quantifier bound (40)"), "{e}");
    assert_eq!(
        qc(&[
            "--quantifier-bound",
            "40",
            &format!("{logistic}{{1;40}} | @. | count")
        ]),
        (true, "41\n".to_string())
    );
    // a written ceiling stands above the bound (ruling 2026-11-28),
    // and an open loop is told the bound the option set
    assert_eq!(
        qc(&[
            "--quantifier-bound",
            "2",
            &format!("{logistic}{{1;3}} | @. | count")
        ]),
        (true, "4\n".to_string())
    );
    let (ok, e) = qc(&[
        "--quantifier-bound",
        "2",
        &format!("{logistic}{{1;}} | @. | count"),
    ]);
    assert!(!ok && e.contains("quantifier bound (2)"), "{e}");
}

/// The root word `version` (ruling 2026-11-21): the calculator names
/// itself and says what it has. Built alone, as its wheel is, it
/// has no adapter and says `adapters: none (the calculator)`. In a
/// run of the whole workspace cargo unifies qua's features, this
/// `qc` is built with the adapters, and `version` says so: the
/// word reports the build, which is its point. So each line is held
/// to what this build of qua reports (the test links the library
/// the program links), and not to one build's answer.
#[test]
fn version_names_the_calculator() {
    let (ok, out) = qc(&["version"]);
    assert!(ok, "{out}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], format!("qc {}", env!("CARGO_PKG_VERSION")));
    let has = qua::compiled_in();
    assert!(has.iter().any(|(what, _)| *what == "adapters"), "{has:?}");
    for (what, has) in has {
        let line = format!("{what}: {has}");
        assert!(lines.contains(&line.as_str()), "{line} is not in:\n{out}");
    }
}

/// A key read as a quantity meets by magnitude at the calculator as
/// it does in `qua` (the review of 2026-11-23): the calculator's door
/// installs no unit resolver, and two readers took "no resolver" for
/// "no unit", so `1 km` missed `1000 m` here alone.
///
/// The keys are read as quantities because the tables declare them
/// so. As TEXTS they are texts, to a correlation's key as to every
/// keyed command (the rule of 2026-11-29: two texts compare as
/// texts), and "1 km" meets no "1000 m"; unit text keyed by its
/// magnitude before.
#[test]
fn a_quantity_keys_a_correlation_by_magnitude_at_the_calculator() {
    let correlated = |ty: &str| -> Vec<String> {
        let (ok, out) = qc(&[&format!(
            concat!(
                r#"#(@(k; b); %("2000 m"; "y"); %("1000 m"; "x"); %("7 m"; "z")) "#,
                r#"| #(-c=:k<{ty}>; -i=:k) | .u "#,
                r#"| #(@(k; a); %("1 km"; 1); %("2 km"; 2); %("3 km"; 3)) "#,
                r#"| #(-c=:k<{ty}>) | correlate($.u; --on=:k)"#,
            ),
            ty = ty
        )]);
        assert!(ok, "{out}");
        out.lines().map(str::to_string).collect()
    };
    assert_eq!(
        correlated("quantity"),
        [
            "#(@(k; a; b);",
            r#"  %(1_km; 1; "x");"#,
            r#"  %(2_km; 2; "y");"#,
            "  %(3_km; 3; null))",
        ]
    );
    assert_eq!(
        correlated("text"),
        [
            "#(@(k; a; b);",
            r#"  %("1_km"; 1; null);"#,
            r#"  %("2_km"; 2; null);"#,
            r#"  %("3_km"; 3; null))"#,
        ]
    );
}

#[test]
fn with_input_the_topic_is_let_through_and_a_projection_refused() {
    // The head reads nothing bare (the user's ruling of 2026-11-28).
    // Where the calculator is handed its input, that text is the
    // head's topic and `$_` denotes it; a projection is refused there
    // as elsewhere, a text on the input being no node and no record.
    // (They were kept as projectors: `= :a + 1` was null, exit 0.)
    for (query, read) in [
        ("= :a", ":a"),
        ("= ::a", "::a"),
        ("= %(x = :a)", ":a"),
        ("= :a + 1", ":a"),
        ("= upper(::a)", "::a"),
        (":a", ":a"),
    ] {
        let (ok, told) = qc_in(&[query], Some(r#"{"a": 1}"#));
        assert!(!ok, "{query} ran: {told}");
        assert!(
            told.contains(&format!(
                "'{read}': the expression head stands on no node and holds no topic yet: \
                 nothing to project from"
            )),
            "{query}: {told}"
        );
    }
    assert_eq!(
        qc_in(&["= $_"], Some(r#"{"a": 1}"#)),
        (true, "{\"a\": 1}\n".to_string())
    );
    assert_eq!(
        qc_in(&["= @($_; $_ + 1)"], Some("5")),
        (true, "@(\"5\"; 6)\n".to_string())
    );
    assert_eq!(qc_in(&["$_ + 1"], Some("5")), (true, "6\n".to_string()));
    // the read after a pipe, of the record the input decodes to
    assert_eq!(
        qc_in(&["= $_ | decode(json) | :a"], Some(r#"{"a": 1}"#)),
        (true, "1\n".to_string())
    );
}

/// A model gives the calculator its units (the user's ruling of
/// 2026-12-01: "qua and qc should read the model file for unit
/// definitions regardless of the source"; `--model` was refused here
/// as a flag that opens a source). The run stays the calculator's
/// own, with its refusals; a model that mounts a source is qua's.
#[test]
fn a_model_gives_the_calculator_its_units() {
    let dir = std::env::temp_dir().join(format!("qc-model-units-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let rack = dir.join("rack.model");
    std::fs::write(&rack, "unit U = 44.45 mm;\n").unwrap();
    let rack = rack.to_str().unwrap();
    assert_eq!(
        qc(&["--model", rack, "3U + 2in"]),
        (true, "4.14285714285714_U\n".to_string())
    );
    assert_eq!(
        qc(&["--model", rack, "3U | convert(mm)"]),
        (true, "133.35_mm\n".to_string())
    );
    // with no model the unit is unknown, and the built-in ones hold
    // under one
    assert_eq!(qc(&["3U + 2in"]).1, "null\n");
    assert_eq!(
        qc(&["--model", rack, "3in | convert(mm)"]),
        (true, "76.2_mm\n".to_string())
    );
    // the piped text is the topic as without a model
    assert_eq!(
        qc_in(&["--model", rack, "| words @| count"], Some("a b c\n")),
        (true, "3\n".to_string())
    );
    // the calculator's refusals are its own under a model too
    let (ok, text) = qc(&["--model", rack, "/rows/*::x"]);
    assert!(!ok && text.contains("reads a document"), "{text}");
    let (ok, text) = qc_in(
        &["--model", rack, "= $_ | .t | /rows/* @| count"],
        Some("a"),
    );
    assert!(
        !ok && text
            .contains("qc is the calculator and has no source: a navigation command names a node"),
        "{text}"
    );
    // a model that mounts a source is qua's
    let mounts = dir.join("mounts.model");
    std::fs::write(&mounts, "unit U = 44.45 mm;\nmount lib=lib.json;\n").unwrap();
    let (ok, text) = qc(&["--model", mounts.to_str().unwrap(), "3U + 2in"]);
    assert!(
        !ok && text.contains("mounts a source ('mount lib.json'), which qc does not open"),
        "{text}"
    );
    // a model file that is not there: a file the run names and
    // cannot open (the user's ruling of 2026-12-23 on L114; it was
    // "Error: parsing model nosuch.model: reading nosuch.model: ...")
    let (ok, text) = qc(&["--model", "nosuch.model", "= 1"]);
    assert!(
        !ok && text.contains(
            "error SOURCE_NOT_OPENED (model): model 'nosuch.model': No such file or directory \
             (os error 2). Check the source: qc man SOURCE_NOT_OPENED"
        ),
        "{text}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A read of the head's own thread is null and told, the bytes `qua`
/// prints for the same query with no source (spec: Expression Head:
/// "a read of the thread's node, a property or a core field, is null
/// as well and is told when the run ends"). The calculator refused
/// the property and the adapter's key, "a path names a node", and
/// told the core field alone (the review of 2026-12-17, fix F39).
#[test]
fn a_read_of_the_heads_thread_is_null_and_told() {
    let run = |query: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_qc"))
            .arg(query)
            .stdin(std::process::Stdio::null())
            .output()
            .expect("qc runs");
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    for read in ["::title", ":::type", ":path", ":name"] {
        let (ok, out, err) = run(&format!("= 3 | {read}"));
        assert!(ok, "{read}: {err}");
        assert_eq!(out, "null\n", "{read}");
        assert!(
            err.starts_with(&format!(
                "warning NOT_A_NODE ({read}): '{read}' was read once after an expression \
                 head, where the thread stands on no node, and answered null"
            )),
            "{read}: {err}"
        );
    }
    // in a bracket the read keeps no thread, and is told the same
    let (ok, out, err) = run("= 3 | [::x]");
    assert!(ok, "{err}");
    assert_eq!(out, "");
    assert!(err.starts_with("warning NOT_A_NODE (::x): "), "{err}");
    // the node of the thread: null
    assert_eq!(
        run("= 3 | $$_"),
        (true, "null\n".to_string(), String::new())
    );
    // and its plural, with the table that holds it
    let read: Vec<(bool, String, String)> = ["= 3 | @@_", "= 3 | #_", "= 3 | @@_::title"]
        .into_iter()
        .map(run)
        .collect();
    assert_eq!(
        read,
        [
            (true, "@(null)\n".to_string(), String::new()),
            (
                true,
                "#(@(topic; position);\n  %(3; null))\n".to_string(),
                String::new()
            ),
            (
                true,
                "@(null)\n".to_string(),
                "warning NOT_A_NODE (::title): '::title' was read once after an expression head, \
                 where the thread stands on no node, and answered null; the head reads no data, \
                 and a query that reads the root opens at it ('^ | ::title'). Spell it another \
                 way: qc man NOT_A_NODE\n"
                    .to_string()
            ),
        ]
    );
    // a path that walks is refused as before
    let (ok, _, err) = run("= sum(/books/*::year)");
    assert!(!ok && err.contains("reads a document"), "{err}");
}

/// A switch that says how a source is read is refused, as the
/// switches that open or translate one are: the calculator opens no
/// source, and each of these was taken and did nothing (the review of
/// 2026-12-17, frontends B15).
#[test]
fn a_switch_of_a_sources_reading_is_refused() {
    for args in [
        vec!["--yaml"],
        vec!["--format", "yaml"],
        vec!["--hidden"],
        vec!["--no-ignore"],
        vec!["--graft"],
        vec!["--no-graft"],
        vec!["--no-pushdown"],
        vec!["--stream"],
        vec!["--no-stream"],
        vec!["--root", "/a"],
        vec!["--refs", "nosuch.json"],
    ] {
        let flag = args[0];
        let mut line = args.clone();
        line.push("1 + 2");
        assert_eq!(
            qc(&line),
            (
                false,
                format!(
                    "Error: qc is the calculator: {flag} says how a source is read, and qc \
                     opens none — run it with qua\n"
                )
            ),
            "{flag}"
        );
    }
    // the switches of the answer's form stay the calculator's
    assert_eq!(qc(&["--json", "1 + 2"]), (true, "[3]\n".to_string()));
}

/// The calculator has `-g` for `--grouping`, as qua has (the user's
/// words of 2026-12-23, "Make sure --grouping and --locale have short
/// opts -g and -l"). Its `-l` is its lines, as it was (spec: Input to
/// a calculator invocation, "A lines option, spelled -l or --lines"),
/// where qua's `-l` is `--locale`: the locale stays long here.
#[test]
fn the_calculator_groups_by_g_and_keeps_l_for_its_lines() {
    let grouped = qc(&["-g", "--locale", "hr-HR", "1234567.5"]);
    assert_eq!(grouped, (true, "1.234.567,5\n".to_string()));
    assert_eq!(
        qc(&["--grouping", "--locale", "hr-HR", "1234567.5"]),
        grouped
    );
    // `-l` is one thread per line, alone and bundled with the switch
    let lines = qc_in(
        &["-l", "--locale", "hr-HR", "-g", "$_ * 2"],
        Some("1234567.5\n2\n"),
    );
    assert_eq!(lines, (true, "2.469.135,0\n4\n".to_string()));
    assert_eq!(
        qc_in(
            &["-gl", "--locale", "hr-HR", "$_ * 2"],
            Some("1234567.5\n2\n")
        ),
        lines
    );
}

/// `-l` before a locale's tag, as on qua's command line, is told for
/// what it is: on the calculator the letter is the lines option, so
/// the tag is the expression's first word and no command. The line
/// said "'hr-HR' is not a command" and no more; it keeps its code and
/// those words, and names `--locale` after them. Only there: a word
/// that is no tag, and a tag beside a `--locale` that is given, are
/// told as they were.
#[test]
fn l_before_a_locales_tag_is_told_as_the_lines_option() {
    let told = (
        false,
        "error SYNTAX (query): parse error: 'hr-HR' is not a command ('qc man' lists the commands); on the calculator '-l' is '--lines', one thread per line of the input: a locale is given there as '--locale hr-HR'\n"
            .to_string(),
    );
    assert_eq!(qc(&["-gl", "hr-HR", "1234567.5"]), told);
    assert_eq!(qc(&["-l", "hr-HR", "1234567.5"]), told);
    assert_eq!(qc(&["-l", "hr-HR 1234567.5"]), told);
    assert_eq!(
        qc(&["-l", "nosuch", "1"]),
        (
            false,
            "error SYNTAX (query): parse error: 'nosuch' is not a command ('qc man' lists the commands)\n"
                .to_string()
        )
    );
    assert_eq!(
        qc(&["-l", "--locale", "de-DE", "hr-HR", "1"]),
        (
            false,
            "error SYNTAX (query): parse error: 'hr-HR' is not a command ('qc man' lists the commands)\n"
                .to_string()
        )
    );
}
