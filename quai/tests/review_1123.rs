//! The session of the review of 2026-11-23: the lines of `quai` and
//! of its notebook runner. Each test is one finding, run on the
//! program.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quai-review1123-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("works.json"),
        r#"{"works": [
  {"title": "Iliad", "author": "Homer", "books": 24},
  {"title": "Odyssey", "author": "Homer", "books": 24},
  {"title": "Histories", "author": "Herodotus", "books": 9},
  {"title": "Faust", "author": "Goethe", "books": 2}
]}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("roles.model"),
        "node /authors/author: /works/*::author;\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("defs.model"),
        "def &epics: /works/*[::author = \"Homer\"];\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("g.defs"),
        "def &goethe: /works/*[::author = \"Goethe\"];\n",
    )
    .unwrap();
    dir
}

/// The session's output lines after its banner, and whether it ended
/// well.
fn quai(dir: &Path, args: &[&str], lines: &str) -> (Vec<String>, String, bool) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_quai"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(lines.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let mut said: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.starts_with("quai — "))
        .map(str::to_string)
        .collect();
    // the line the session ends on at the end of its input
    if said.last().is_some_and(String::is_empty) {
        said.pop();
    }
    (
        said,
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.success(),
    )
}

/// `&N!`, the live reading, runs as any line does: through the
/// session's model. It never went through it, so a line that reads a
/// model's role answered 3 and its `&N!` answered 0.
#[test]
fn the_live_reading_goes_through_the_model() {
    let d = scratch("live");
    let (said, err, _) = quai(
        &d,
        &["--model", "roles.model", "works.json"],
        "/authors/author @| count\n&1!\n:quit\n",
    );
    assert_eq!(said, ["3", "3"], "{err}");
}

/// A model's definitions and a `--defs` file's are both in the
/// session: the table was assigned at each seeding, so the second
/// dropped the first.
#[test]
fn a_models_definitions_stay_beside_a_definitions_files() {
    let d = scratch("defs");
    let (said, err, _) = quai(
        &d,
        &["--model", "defs.model", "--defs", "g.defs", "works.json"],
        "&epics::title\n&goethe::title\n:quit\n",
    );
    assert_eq!(said, ["Iliad", "Odyssey", "Faust"], "{err}");
}

/// A remount keeps the session's memory: a fresh one was made for
/// every rebuilt executor, so `mount ?null=NA` lost what the session
/// had pushed with `| ,name`.
#[test]
fn a_remount_keeps_what_the_session_pushed() {
    let d = scratch("memory");
    let (said, err, _) = quai(
        &d,
        &["works.json"],
        "= 5 | ,x\nmount ?null=NA\n= $,x\n:quit\n",
    );
    // (the push itself prints no line, ruling 2026-11-24; the mount
    // line says where the sources stand, as every mount line does,
    // and the read after it answers)
    assert_eq!(
        said,
        [
            "mounted: / (an apex mount: the one source is the root)",
            "5"
        ],
        "{err}"
    );
}

/// The REPL prints a cell under the session's `pretty` setting, as
/// the runner and `qua` do: `session(--pretty=always)` was accepted
/// and not applied.
#[test]
fn the_repl_prints_under_the_sessions_pretty_setting() {
    let d = scratch("pretty");
    let (said, err, _) = quai(
        &d,
        &["works.json"],
        "session(--pretty=always)\n/works/* @| [1] | %(::title; ::books)\n:quit\n",
    );
    assert_eq!(said, [r#"%(title = "Iliad";"#, "  books = 24)"], "{err}");
    // The cell that sets the session is a cell like another: nothing
    // is told of it. (Pin 48 told "&1 is not referenceable": every
    // cell is made a definition, and a refusal meant for a command's
    // call, `def &t: upper(::title);`, took the session statement
    // for one by its shape, a name and a parenthesis.)
    assert!(!err.contains("not referenceable"), "{err}");
}

/// A parse error's position is told in the line as it was written,
/// whatever the session's table holds in front of it.
#[test]
fn a_lines_error_is_placed_in_the_line() {
    let d = scratch("position");
    let line = "/works/*::title | foo\n:quit\n";
    // (the session tells a refusal on its standard error)
    let (_, alone, _) = quai(&d, &["works.json"], line);
    let (_, with_defs, _) = quai(&d, &["--defs", "g.defs", "works.json"], line);
    assert!(alone.contains("(at character 19)"), "{alone}");
    assert!(with_defs.contains("(at character 19)"), "{with_defs}");
    // and the hint names the manual as a session opens it
    assert!(alone.contains("('man' lists the commands)"), "{alone}");
}

/// The runner asks the parsed cell whether it closes with a session
/// push: it asked the text for a `|` followed by a comma, and a cell
/// whose string held the two printed nothing.
#[test]
fn a_cell_whose_text_holds_a_pipe_and_a_comma_is_printed() {
    let d = scratch("silent");
    std::fs::write(
        d.join("nb.quai"),
        "A notebook.\n\n    = \"a |,b\"\n\n    = @(1; 2) | join(\" |, \")\n\n    = 5 | ,x\n\n    = $,x\n",
    )
    .unwrap();
    let (said, err, ok) = quai(&d, &["--run", "nb.quai", "works.json"], "");
    assert!(ok, "{said:?}\n{err}");
    let text = said.join("\n");
    assert!(text.contains("&1  = \"a |,b\"\n    a |,b"), "{text}");
    assert!(text.contains("    1 |, 2"), "{text}");
    // a session push itself prints no line, and the value is there
    assert!(text.contains("&3  = 5 | ,x\n\n&4  = $,x\n    5"), "{text}");
}

/// A cell that holds a definition and its query is run whole, as
/// `qua` runs it: it was sent to the table and refused. A definition
/// cell that fails takes its number, as every refused cell does.
#[test]
fn a_cell_with_a_definition_and_its_query_is_a_query() {
    let d = scratch("defcell");
    std::fs::write(
        d.join("nb.quai"),
        "A notebook.\n\n    def &homer: [::author = \"Homer\"];\n    /works/* @| &homer @| count\n\n    /works/*::title @| count\n",
    )
    .unwrap();
    let (said, err, ok) = quai(&d, &["--run", "nb.quai", "works.json"], "");
    assert!(ok, "{said:?}\n{err}");
    let text = said.join("\n");
    assert!(text.contains("\n    2\n"), "{text}");
    assert!(
        text.contains("&2  /works/*::title @| count\n    4"),
        "{text}"
    );
}

/// A session with no source stands on the bare root with the
/// composing layer, as `qua` does, so a graft on demand of a literal
/// answers. It stood on an empty JSON document with no layer, and
/// refused what `qua` answers ("this host has none"). The line opens
/// at the root: a line that opens with an expression head navigates
/// nowhere, the document it grafted included (the user's ruling of
/// 2026-12-22).
#[test]
fn a_session_with_no_source_grafts_a_literal() {
    let d = scratch("bare");
    let (said, err, ok) = quai(
        &d,
        &[],
        "^ | \"{\\\"a\\\":[1,2]}\" | graft(json) | /a/*::\n= 2 + 3\n",
    );
    assert!(ok, "{said:?}\n{err}");
    assert_eq!(said, ["1", "2", "5"], "{err}");
}

/// A model cell is checked where it is applied, against the sources
/// it stands over: a `ref` whose target is not there was taken, and
/// every later cell told the refusal as its own. The refused cell
/// leaves the session as it was, so the cells after it run.
#[test]
fn a_model_cell_is_checked_where_it_is_applied() {
    let d = scratch("modelcell");
    std::fs::write(
        d.join("nb.quai"),
        "A notebook.\n\n    ref /works/*::author --> nowhere;\n\n    /works/* @| count\n",
    )
    .unwrap();
    let (said, err, ok) = quai(&d, &["--run", "nb.quai", "works.json"], "");
    let text = said.join("\n");
    assert!(!ok, "{text}\n{err}");
    assert!(
        text.contains("ref target 'nowhere' names nothing"),
        "{text}\n{err}"
    );
    assert_eq!(text.matches("names nothing").count(), 1, "{text}");
    assert!(text.contains("/works/* @| count\n    4"), "{text}");
}

/// In the REPL a word the manual does not know is an error, told on
/// the error stream with its word (it went to the output with none),
/// and a mount line that names a target is the mount statement (the
/// user's rulings of 2026-12-01; it went to the parser, "expected a
/// navigation operator before 'mount'", and then was told that the
/// line only reads a source again).
#[test]
fn the_repl_tells_a_manual_miss_and_takes_a_mount_with_a_target() {
    let d = scratch("repl-lines");
    let (said, err, _) = quai(
        &d,
        &["works.json"],
        "man nosuch
mount lib=works.json
/lib/works/* @| count
",
    );
    assert!(
        said.contains(&"mounted: /lib".to_string()),
        "{said:?}\n{err}"
    );
    assert_eq!(
        said.last().map(String::as_str),
        Some("4"),
        "{said:?}\n{err}"
    );
    assert!(err.contains("error: no command 'nosuch'"), "{err}");
    assert!(!err.contains("navigation operator"), "{err}");
}
