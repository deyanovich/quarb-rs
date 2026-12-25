//! A served program that exits before `qua` has written to it is
//! refused in words, every run. `qua` restores the default SIGPIPE
//! for its own stdout (`qua … | head` ends quietly), and under it the
//! write of the handshake to a program that had already exited
//! killed `qua`: exit 141, nothing printed, where the guide shows
//! "spawning served adapter". The write races the program's exit, so
//! it showed under load alone (lang's corpus run of 2026-12-10: 42 of
//! 400 runs four at a time, on 0.78.0 as on the candidate of 0.79).
//!
//! The runs of the first two tests are many and several at a time for
//! that reason: one run alone answered right before the mend too. The
//! third case needs no race: a program that answers the handshake and
//! exits has gone before the next request, and that write killed
//! `qua` on every run.

fn run(args: &[&str]) -> (Option<i32>, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

/// `runs` runs of `qua QUERY MOUNT`, `at_once` at a time: every one
/// exits 1 with `words` on its standard error and nothing on its
/// standard output.
fn every_run_says(mount: &'static str, words: &'static str, runs: usize, at_once: usize) {
    let workers: Vec<_> = (0..at_once)
        .map(|_| {
            std::thread::spawn(move || {
                (0..runs / at_once)
                    .map(|_| run(&["/books/*", mount]))
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    for worker in workers {
        for (code, out, err) in worker.join().unwrap() {
            assert_eq!(code, Some(1), "{mount}: exit {code:?}, stderr {err:?}");
            assert!(
                err.contains("spawning served adapter") && err.contains(words),
                "{mount}: {err:?}"
            );
            assert_eq!(out, "", "{mount}");
        }
    }
}

/// The guide's own case: a program whose first line is no handshake.
#[test]
fn a_program_whose_first_line_is_no_message() {
    every_run_says(
        "serve:echo hello",
        "serve: bad message: expected value at line 1 column 1",
        96,
        8,
    );
}

/// A program that writes nothing and exits.
#[test]
fn a_program_that_says_nothing() {
    every_run_says("serve:true", "serve: server closed the stream", 96, 8);
}

/// What a run says of a program that stopped answering, for the two
/// ways it stops.
const CLOSED: &str = "warning SERVE_UNANSWERED (source): the program of serve:echo \
    '{\"serve\":1}' stopped answering after the handshake: its stream closed before it \
    answered a 'root' request; a request left unanswered takes what its operation answers by \
    default, so the result can be short or empty\n";
const NO_MESSAGE: &str = "warning SERVE_UNANSWERED (source): the program of serve:printf \
    '{\"serve\":1}\\nloading\\n' stopped answering after the handshake: what it wrote for \
    a 'root' request is no message (bad message: expected value at line 1 column 1); a \
    request left unanswered takes what its operation answers by default, so the result can \
    be short or empty\n";

/// A program that answers the handshake and exits. The guide: "A
/// program that stops answering in the middle of a run therefore
/// leaves a short answer and no refusal". Every request after the
/// handshake is written to a closed pipe and takes its default, and
/// the run says so, once for the mount however many requests it
/// left: SERVE_UNANSWERED (the user's ruling AS252 of 2026-12-11).
/// The answer was short with no word and exit 0.
#[test]
fn a_program_that_goes_after_the_handshake_is_told_once() {
    for _ in 0..8 {
        let (code, out, err) = run(&["/books/*", r#"serve:echo '{"serve":1}'"#]);
        assert_eq!(code, Some(0), "stderr {err:?}");
        assert_eq!(out, "");
        assert_eq!(err, CLOSED);
    }
    // a script that must not pass over it asks for the warnings
    let (code, out, _) = run(&[
        "--fail-on-warning",
        "/books/*",
        r#"serve:echo '{"serve":1}'"#,
    ]);
    assert_eq!((code, out.as_str()), (Some(3), ""));
    // at the level of errors alone it is raised and not shown
    let (code, out, err) = run(&[
        "--diagnostics=error",
        "/books/*",
        r#"serve:echo '{"serve":1}'"#,
    ]);
    assert_eq!((code, out.as_str(), err.as_str()), (Some(0), "", ""));
}

/// A program that writes a line that is no message after the
/// handshake and goes: the first request reads the line, the next
/// ones meet the closed stream, and the run tells the first alone.
#[test]
fn a_line_that_is_no_message_after_the_handshake_is_told_once() {
    for _ in 0..8 {
        let (code, out, err) = run(&["/books/*", r#"serve:printf '{"serve":1}\nloading\n'"#]);
        assert_eq!(code, Some(0), "stderr {err:?}");
        assert_eq!(out, "");
        assert_eq!(err, NO_MESSAGE);
    }
}

/// A program that answers every request with an error stays silent:
/// an older server errs on an operation it does not know, and the
/// default is the protocol at work.
#[test]
fn an_answer_that_is_an_error_stays_silent() {
    let (code, out, err) = run(&[
        "/books/*",
        "serve:read hello; echo '{\"serve\":1}'; \
         while read request; do echo '{\"error\":\"no such operation\"}'; done",
    ]);
    assert_eq!((code, out.as_str(), err.as_str()), (Some(0), "", ""));
}

/// A program that goes on answering after one line that is no
/// message: the protocol carries no number of the request, so the
/// stream is out of step from that line on, and the adapter reads it
/// no more. Every request after takes its default, which is what the
/// warning says ("short or empty"). Until 0.80 the requests went on,
/// each given the answer to the one before it: a shelf of three
/// answered null, Iliad, Odyssey, the second node under the first's
/// name (the review of 2026-12-17, frontends B3).
#[test]
fn a_stray_line_ends_the_reading_of_the_stream() {
    const SHELF: &str = r#"# a root with three children named Iliad, Odyssey, Aeneid; with an
# operand, one line that is no message before the first `name` answer
stray=$1
told=
while IFS= read -r line; do
  case $line in
    *'"op":"hello"'*) echo '{"serve":1,"name":"shelf","formats":["json"]}' ;;
    *'"op":"root"'*) echo '{"node":0}' ;;
    *'"op":"children"'*)
      case $line in
        *'"node":0'*) echo '{"nodes":[1,2,3]}' ;;
        *) echo '{"nodes":[]}' ;;
      esac ;;
    *'"op":"name"'*)
      if [ -n "$stray" ] && [ -z "$told" ]; then
        told=1
        echo 'loading the shelf...'
      fi
      case $line in
        *'"node":1'*) echo '{"name":"Iliad"}' ;;
        *'"node":2'*) echo '{"name":"Odyssey"}' ;;
        *'"node":3'*) echo '{"name":"Aeneid"}' ;;
        *) echo '{"name":null}' ;;
      esac ;;
    *'"op":"parent"'*)
      case $line in
        *'"node":0'*) echo '{"node":null}' ;;
        *) echo '{"node":0}' ;;
      esac ;;
    *'"op":"traits"'*) echo '{"traits":[]}' ;;
    *'"op":"properties"'*) echo '{"properties":[]}' ;;
    *) echo '{"error":"unknown op"}' ;;
  esac
done
"#;
    let dir = std::env::temp_dir().join(format!("quarb-serve-stray-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let shelf = dir.join("shelf.sh");
    std::fs::write(&shelf, SHELF).unwrap();
    let plain = format!("serve:sh {}", shelf.display());
    let stray = format!("serve:sh {} stray", shelf.display());
    let (code, out, err) = run(&["/* | :name", &plain]);
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (Some(0), "Iliad\nOdyssey\nAeneid\n", "")
    );
    let (code, out, err) = run(&["/* | :name", &stray]);
    let told = err.replace(&shelf.display().to_string(), "SHELF");
    // (every answer after the stray line is the operation's own
    // default: it was "null, Iliad, Odyssey", each answer read for
    // the request before its own)
    assert_eq!(
        (code, out.as_str(), told.as_str()),
        (
            Some(0),
            "null\nnull\nnull\n",
            "warning SERVE_UNANSWERED (source): the program of serve:sh SHELF stray stopped \
             answering after the handshake: what it wrote for a 'name' request is no message \
             (bad message: expected value at line 1 column 1); a request left unanswered takes \
             what its operation answers by default, so the result can be short or empty\n"
        )
    );
}
