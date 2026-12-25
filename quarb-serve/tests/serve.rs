//! Identity: a JSON document served over the protocol answers
//! exactly like the direct adapter.

use quarb_serve::ServeAdapter;

const DOC: &str = r#"{"books": [
  {"title": "Dracula", "price": 9.99},
  {"title": "Anna Karenina", "price": 7.5},
  {"title": "The Histories", "price": 22.5}
]}"#;

#[test]
fn served_equals_direct() {
    let dir = std::env::temp_dir().join("quarb-serve-test");
    std::fs::create_dir_all(&dir).unwrap();
    let doc = dir.join("store.json");
    std::fs::write(&doc, DOC).unwrap();

    let served = ServeAdapter::spawn(&format!(
        "{} {}",
        env!("CARGO_BIN_EXE_quarb-serve-json"),
        doc.display()
    ))
    .unwrap();
    assert_eq!(served.name, "json-file");
    let direct = quarb_json::JsonAdapter::parse(DOC).unwrap();

    for q in [
        "/books/*/title::",
        "/books/*[/price:: < 10]/title::",
        "/books/*/price:: @| sum",
        "/books/* @| count",
    ] {
        let a = match quarb::run(q, &served).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
            _ => panic!("values expected"),
        };
        let b = match quarb::run(q, &direct).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
            _ => panic!("values expected"),
        };
        assert_eq!(a, b, "served/direct divergence for {q}");
    }
}

/// A program that is no server is refused in the same words every
/// time, whether it had exited before the handshake was written or
/// not. `echo hello` writes one line that is no message and exits:
/// the write of the handshake races its exit, and through 0.78 the
/// run that lost the race answered "Broken pipe" here (and, under
/// qua's default SIGPIPE, was killed with no word). `true` writes
/// nothing.
#[test]
fn a_program_that_is_no_server_is_refused_in_the_same_words() {
    let refused = |command: &str| match ServeAdapter::spawn(command) {
        Ok(_) => "spawned".to_string(),
        Err(e) => e.to_string(),
    };
    for _ in 0..200 {
        assert_eq!(
            refused("echo hello"),
            "serve: bad message: expected value at line 1 column 1"
        );
        assert_eq!(refused("true"), "serve: server closed the stream");
    }
}

/// SERVE_UNANSWERED (the user's ruling AS252 of 2026-12-11): a
/// program that answers the handshake and goes leaves every request
/// after it unanswered. Each takes its default, and the mount tells
/// it once however many there were. Where no run is open, a host
/// reading the source itself, the warning waits with what the mounts
/// raised. A run tells its own.
#[test]
fn a_program_gone_after_the_handshake_is_told_once_per_mount() {
    use quarb::ArborAdapter;
    const TOLD: &str = "warning SERVE_UNANSWERED (source): the program of serve:echo \
        '{\"serve\":1}' stopped answering after the handshake: its stream closed before it \
        answered a 'root' request; a request left unanswered takes what its operation answers \
        by default, so the result can be short or empty";
    let _ = quarb::take_at_mount();
    let gone = ServeAdapter::spawn(r#"echo '{"serve":1}'"#).unwrap();
    let root = gone.root();
    assert!(gone.children(root).is_empty());
    assert_eq!(gone.name(root), None);
    assert_eq!(gone.property(root, "title"), None);
    let told: Vec<String> = quarb::take_at_mount().iter().map(|d| d.line()).collect();
    assert_eq!(told, [TOLD]);
    assert!(quarb::take_at_mount().is_empty());
    // a run over it answers nothing and is told once, as a host
    // tells it: what waits, then the run's own
    let out = quarb::Query::parse("/books/*/title::", &gone)
        .unwrap()
        .run(&gone, &quarb::Run::default())
        .unwrap();
    assert!(match &out.result {
        quarb::QueryResult::Values(vs) => vs.is_empty(),
        quarb::QueryResult::Nodes(ns) => ns.is_empty(),
    });
    let told: Vec<String> = quarb::take_at_mount()
        .iter()
        .chain(out.diagnostics.iter())
        .map(|d| d.line())
        .collect();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].starts_with(
            "warning SERVE_UNANSWERED (source): the program of serve:echo '{\"serve\":1}' \
             stopped answering after the handshake: its stream closed before it answered a '"
        ),
        "{told:?}"
    );
    assert!(quarb::take_at_mount().is_empty());
}
