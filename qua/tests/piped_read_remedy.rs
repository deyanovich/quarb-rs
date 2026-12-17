//! NOT_A_VALUE names the piped read where a value command's first
//! written operand is a read and its thread stands on a node with
//! nothing projected.
//!
//! From 0.79 the head of a field reads the pipe as the head of a
//! stage does, so `at = strptime(::stamp; "%m/%d/%Y")` in a record
//! after a pipe reads the row and takes the stamp for its format:
//! it answers null with this warning alone, where 0.78 answered the
//! instant. The warning printed the call with its operands already
//! read, so the read was gone from it, and proposed `:: |
//! strptime(…)`, which projects the row (lang's finding on the pin
//! dev-2723acbb, 2026-12-09). It is told by the call as written now,
//! with the piped read before the general remedy. Wording only: no
//! answer moves.

/// A directory of the test's own, removed when the test ends.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("quarb-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(dir: &std::path::Path, query: &str) -> (String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args([query, "ops.csv"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success(), "{query}: {out:?}");
    (
        String::from_utf8(out.stdout)
            .unwrap()
            .trim_end()
            .to_string(),
        String::from_utf8(out.stderr)
            .unwrap()
            .trim_end()
            .to_string(),
    )
}

fn ops(tag: &str) -> Scratch {
    let scratch = Scratch::new(tag);
    std::fs::write(
        scratch.0.join("ops.csv"),
        "job,stamp\nbackup,07/10/2026 11:00 PM\nindex,07/11/2026 02:10 AM\n",
    )
    .unwrap();
    scratch
}

const PIPED: &str = "warning NOT_A_VALUE (pipeline): 'strptime(::stamp; \"%m/%d/%Y %I:%M %p\")' \
                     reads a value: 2 threads stand on a node with nothing projected (the \
                     first: /row) and answer null; '::stamp' is an operand here: where it is \
                     the input, pipe it, '::stamp | strptime(\"%m/%d/%Y %I:%M %p\")'; else \
                     project the value first: ':: | strptime(::stamp; \"%m/%d/%Y %I:%M %p\")'. \
                     Spell it another way: qua man NOT_A_VALUE";

#[test]
fn at_a_stage_the_read_is_named_and_piped() {
    let d = ops("piped-stage");
    let (out, err) = run(&d.0, r#"/row | strptime(::stamp; "%m/%d/%Y %I:%M %p")"#);
    assert_eq!(out, "null\nnull");
    assert_eq!(err, PIPED);
}

#[test]
fn in_a_field_the_read_is_named_and_piped() {
    let d = ops("piped-field");
    let (out, err) = run(
        &d.0,
        r#"/row | %(::job; at = strptime(::stamp; "%m/%d/%Y %I:%M %p"))"#,
    );
    assert_eq!(
        out,
        "%(job = \"backup\"; at = null)\n%(job = \"index\"; at = null)"
    );
    assert_eq!(err, PIPED);
    // the piped read is what the warning says it is
    let (out, err) = run(
        &d.0,
        r#"/row | %(::job; at = ::stamp | strptime("%m/%d/%Y %I:%M %p"))"#,
    );
    assert_eq!(
        out,
        "%(job = \"backup\"; at = 2026-07-10T23:00:00)\n%(job = \"index\"; at = 2026-07-11T02:10:00)"
    );
    assert_eq!(err, "");
}

#[test]
fn every_other_command_keeps_the_general_remedy() {
    let d = ops("piped-other");
    for (query, command) in [
        ("/row | upper", "upper"),
        ("/row | lpad(12)", "lpad(12)"),
        ("/row | cc + 1", "cc"),
    ] {
        let (_, err) = run(&d.0, query);
        assert_eq!(
            err,
            format!(
                "warning NOT_A_VALUE (pipeline): '{command}' reads a value: 2 threads stand on \
                 a node with nothing projected (the first: /row) and answer null; project the \
                 value first: ':: | {command}'. Spell it another way: qua man NOT_A_VALUE"
            ),
            "{query}"
        );
    }
    // a projection its writer marked as an operand is one: no piped
    // read is proposed for it
    let (out, err) = run(&d.0, "/row | %(d = levenshtein(&::job))");
    assert_eq!(out, "%(d = null)\n%(d = null)");
    assert!(
        err.contains("project the value first: ':: | levenshtein(")
            && !err.contains("is an operand here"),
        "{err}"
    );
}
