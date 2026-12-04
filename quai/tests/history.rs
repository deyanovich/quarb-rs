//! The history suffixes (spec: .quai; quai's `:help`): `&N=` replays
//! line N's frozen footprint, `&N!` re-runs line N against a freshly
//! read source — in the session and in the `.quai` runner alike, and
//! a session goes on (and ends) cleanly after a frozen replay.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn scratch() -> PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("quai-history-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("books.json"),
        r#"{"books": [{"title": "Anna Karenina", "price": 25}, {"title": "Iliad", "price": 18}]}"#,
    )
    .unwrap();
    dir
}

fn quai(dir: &Path, args: &[&str], lines: &str) -> (String, String, bool) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_quai"))
        .args(args)
        .arg("books.json")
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
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.success(),
    )
}

#[test]
fn a_session_goes_on_after_a_frozen_replay() {
    let dir = scratch();
    let (out, err, ok) = quai(&dir, &[], "/books/*/title::\n&1=\n&1!\n:quit\n");
    assert!(ok, "{err}");
    assert!(!err.contains("panicked"), "{err}");
    assert_eq!(out.matches("Anna Karenina").count(), 3, "{out}");
}

#[test]
fn the_runner_reads_the_history_suffixes() {
    let dir = scratch();
    std::fs::write(
        dir.join("cells.quai"),
        "    /books/*/title::\n\n    &1=\n\n    &1!\n",
    )
    .unwrap();
    let (out, err, ok) = quai(&dir, &["--run", "cells.quai"], "");
    assert!(ok, "{out}\n{err}");
    assert!(out.contains("&2  &1="), "{out}");
    assert!(out.contains("&3  &1!"), "{out}");
    assert_eq!(out.matches("    Anna Karenina").count(), 3, "{out}");
    assert!(!out.contains("error:"), "{out}");
}

#[test]
fn the_runner_refuses_a_replay_of_a_line_that_has_not_run() {
    let dir = scratch();
    std::fs::write(dir.join("cells.quai"), "    &9=\n").unwrap();
    let (out, _, ok) = quai(&dir, &["--run", "cells.quai"], "");
    assert!(!ok);
    assert!(out.contains("&9= has no captured result"), "{out}");
}

#[test]
fn the_runner_reads_a_hash_inside_a_cell_as_the_query_s_own() {
    let dir = scratch();
    std::fs::write(
        dir.join("cells.quai"),
        "    = #(@(A; B); %(1; \"x\"))\n\n    = 5\n\n    &1=\n",
    )
    .unwrap();
    let (out, err, ok) = quai(&dir, &["--run", "cells.quai"], "");
    assert!(ok, "{out}\n{err}");
    assert!(!out.contains("error:"), "{out}");
    assert!(out.contains("&2  = 5"), "{out}");
    assert!(out.contains("&3  &1="), "{out}");
}

/// A history reference heads a pipeline (finding 2026-11-05): `&N=`
/// hands the captured result to the tail, `&N!` the live re-run, as
/// the bare `&N | …` re-runs the line through the macro table; a
/// session recall in parentheses opens a query.
#[test]
fn the_runner_reads_a_history_reference_heading_a_pipeline() {
    let dir = scratch();
    std::fs::write(
        dir.join("cells.quai"),
        "    /books/*/price::\n\n    &1= | ($_ * 2)\n\n    &1! @| sum\n\n    &1 @| count\n\n    \
         /books/* @| # | ,t\n\n    ($,t | count)\n\n    &1= @| sum\n",
    )
    .unwrap();
    let (out, err, ok) = quai(&dir, &["--run", "cells.quai"], "");
    assert!(ok, "{out}\n{err}");
    assert!(!out.contains("error:"), "{out}");
    assert!(
        out.contains("&2  &1= | ($_ * 2)\n    50\n    36\n"),
        "{out}"
    );
    assert!(out.contains("&3  &1! @| sum\n    43\n"), "{out}");
    assert!(out.contains("&4  &1 @| count\n    2\n"), "{out}");
    assert!(out.contains("&6  ($,t | count)\n    2\n"), "{out}");
    assert!(out.contains("&7  &1= @| sum\n    43\n"), "{out}");
}

/// A value-headed cell — a constructor, a literal — is recalled like
/// any other: `&N | ,df` files the cell's value, `&N=` and `&N!`
/// stand too (finding 2026-11-05: a `@(…)` head read as the
/// aggregation pipe, so the line never became a macro).
#[test]
fn a_constructor_headed_cell_is_recalled() {
    let dir = scratch();
    std::fs::write(
        dir.join("cells.quai"),
        "    @(%(Name = \"a\"; Age = 1); %(Name = \"b\"; Age = 2)) | #\n\n    &1 | ,df\n\n    \
         ($,df | count)\n\n    &1= | count\n\n    &1! | count\n\n    @%(@(a); %(1); %(2))\n\n    &6 | count\n",
    )
    .unwrap();
    let (out, err, ok) = quai(&dir, &["--run", "cells.quai"], "");
    assert!(ok, "{out}\n{err}");
    assert!(!out.contains("error:"), "{out}");
    assert!(out.contains("&3  ($,df | count)\n    2\n"), "{out}");
    assert!(out.contains("&4  &1= | count\n    2\n"), "{out}");
    assert!(out.contains("&5  &1! | count\n    2\n"), "{out}");
    assert!(out.contains("&7  &6 | count\n    2\n"), "{out}");
}

/// A headed frozen reference to a line with no result (`&9= | …`) in
/// a notebook reports its error and the runner goes on: matched in
/// place, the session's borrow lived across the arms and the error
/// arm panicked ("RefCell already borrowed"), losing every cell
/// after it (the code review of 2026-11-10).
#[test]
fn the_runner_survives_a_headed_reference_to_an_empty_line() {
    let dir = scratch();
    std::fs::write(
        dir.join("nb.quai"),
        "    &9= @| count\n\n    /books/*::title\n",
    )
    .unwrap();
    let (out, err, ok) = quai(&dir, &["--run", "nb.quai"], "");
    assert!(!err.contains("panicked"), "{err}");
    assert!(out.contains("&9= has no captured result"), "{out}");
    // the cell after it ran
    assert!(
        out.contains("Anna Karenina") && out.contains("Iliad"),
        "{out}"
    );
    // and the run reports the failed cell by its exit
    assert!(!ok);
}

/// `&_` is the line before this one and `&-N` the line N back
/// (ruling 2026-11-11), the interactive forms of `&N`: resolved to
/// the label before anything reads the line, so the suffixes and a
/// pipe tail work on them, the history keeps the label, and a line
/// that failed (it took no label) is not "the previous line".
#[test]
fn the_previous_line_forms_resolve_to_a_label() {
    let dir = scratch();
    let (out, err, ok) = quai(
        &dir,
        &[],
        "/books/*/title::\n\
         &_ @| count\n\
         /books/*/titel:: |\n\
         &_\n\
         &-3 | upper\n\
         &_=\n\
         = \"&_ is text here\"\n\
         :history\n\
         :quit\n",
    );
    assert!(ok, "{err}");
    // &1 the titles, &2 the count, the typo no label, &3 = &2 again
    assert!(out.contains("Iliad\n2\n2\n"), "{out}");
    // &4 = `&-3 | upper`, three back from the fifth line: &1
    assert!(out.contains("ANNA KARENINA\nILIAD\n"), "{out}");
    // &5 = `&_=`, the frozen &4
    assert_eq!(out.matches("ANNA KARENINA").count(), 2, "{out}");
    // a text is not touched
    assert!(out.contains("&_ is text here"), "{out}");
    // the history carries the labels the forms resolved to
    assert!(out.contains("def &2: &1 @| count ;"), "{out}");
    assert!(out.contains("def &3: &2 ;"), "{out}");
    assert!(out.contains("def &4: &1 | upper ;"), "{out}");
    assert!(!out.contains("def &2: &_"), "{out}");
    // only the typo reached the engine as an error
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.contains("expected a command name after '|'"), "{err}");
}

#[test]
fn a_previous_line_form_before_the_first_line_is_refused() {
    let dir = scratch();
    let (out, err, ok) = quai(&dir, &[], "&_\n/books/*/title::\n&-5\n&-0\n&_x\n:quit\n");
    assert!(ok, "{err}");
    assert!(err.contains("'&_': no line before this one"), "{err}");
    assert!(
        err.contains("'&-5': no line 5 back (1 ran before this one)"),
        "{err}"
    );
    assert!(err.contains("'&-0' names this line itself"), "{err}");
    // `&_x` stays what it was: no fragment name after the sigil
    assert!(err.contains("expected a fragment name after '&'"), "{err}");
    assert_eq!(out.matches("Anna Karenina").count(), 1, "{out}");
}

/// A `.quai` file names its cell: "the previous cell" would break
/// in silence when cells are reordered. The cell takes its number,
/// so the labels after it still match the file's.
#[test]
fn the_runner_refuses_the_previous_line_forms() {
    let dir = scratch();
    std::fs::write(
        dir.join("cells.quai"),
        "    /books/*/title::\n\n    &_ @| count\n\n    &1 @| count\n",
    )
    .unwrap();
    let (out, _, ok) = quai(&dir, &["--run", "cells.quai"], "");
    assert!(!ok);
    assert!(
        out.contains(
            "error: '&_' is the interactive form of a session: a notebook names its cell ('&N')"
        ),
        "{out}"
    );
    assert!(out.contains("&3  &1 @| count\n    2"), "{out}");
}

/// An error the engine raises is told in the session as its
/// diagnostic's line, as every host prints the record (rulings
/// 2026-11-18): the code and the site, the message as it always
/// read, the door to the code's remedy where it has one; until 0.72
/// `error: MESSAGE`. `man CODE` is a line of the session. A refusal
/// of the session's own has no code and is told as before.
#[test]
fn an_engine_error_is_told_under_its_code() {
    let dir = scratch();
    std::fs::write(
        dir.join("cells.quai"),
        "    /books/* @| nosuch\n\n    = \"1 kg\" | convert(m)\n\n    &_ @| count\n\n    \
         /books/*/title:: @| count\n",
    )
    .unwrap();
    let (out, _, ok) = quai(&dir, &["--run", "cells.quai"], "");
    assert!(!ok);
    assert!(
        out.contains(
            "&1  /books/* @| nosuch\n    error SYNTAX (query): parse error: 'nosuch' is not a \
             command ('man' lists the commands)"
        ),
        "{out}"
    );
    assert!(
        out.contains(
            "&2  = \"1 kg\" | convert(m)\n    error REFUSED (query): refused: convert(m): a \
             quantity converts within its own dimension, and these are unlike (kg and m)\n"
        ),
        "{out}"
    );
    // the session's own refusal: no code
    assert!(
        out.contains("    error: '&_' is the interactive form of a session"),
        "{out}"
    );
    assert!(
        out.contains("&4  /books/*/title:: @| count\n    2"),
        "{out}"
    );
    // the interactive session prints the same line on stderr
    let (_, err, _) = quai(&dir, &[], "/books/* @| nosuch\n");
    assert!(
        err.contains("error SYNTAX (query): parse error: 'nosuch' is not a command"),
        "{err}"
    ); // a mount argument the engine refuses ends the session before
    // its first line, and is told the same way, the site the mount
    let (out, err, ok) = quai(&dir, &["--run", "cells.quai", "py=python:python3"], "");
    assert!(!ok);
    assert_eq!(out, "");
    assert!(
        err.starts_with("error SYNTAX (mount): parse error: 'py=python:python3' names no module: "),
        "{err}"
    );
}

/// The stored result is `&N=` (the user's ruling of 2026-11-25), with
/// the relative forms and a pipe tail; `&N#`, its spelling through
/// 0.74, is refused naming the new one, in the terminal and in a
/// notebook. A relative form is turned into its number before the
/// head is read, and the resolver reads the suffix before it lexes
/// the line: a glued `=` is no token of the language.
#[test]
fn the_stored_result_is_the_equals_suffix_and_the_hash_is_refused() {
    let dir = scratch();
    let (out, err, ok) = quai(
        &dir,
        &[],
        "/books/*/price::\n&1=\n&_=\n&-2= @| sum\n&_= | ($_ * 2)\n&1#\n&_#\n&1# | count\n:quit\n",
    );
    assert!(ok, "{err}");
    // lines 1 to 3 answer the two prices, line 4 their sum, line 5
    // the sum doubled
    assert_eq!(out.matches("25\n18\n").count(), 3, "{out}");
    assert!(out.contains("43\n86\n"), "{out}");
    assert_eq!(
        err.lines()
            .filter(|l| l.contains("is retired"))
            .collect::<Vec<_>>(),
        [
            "error: '&1#' is retired: the stored result of line 1 is '&1='",
            "error: '&5#' is retired: the stored result of line 5 is '&5='",
            "error: '&1#' is retired: the stored result of line 1 is '&1='",
        ],
        "{err}"
    );
    // a notebook's cell
    std::fs::write(
        dir.join("cells.quai"),
        "    /books/*/title::\n\n    &1#\n\n    &1=\n",
    )
    .unwrap();
    let (out, _, ok) = quai(&dir, &["--run", "cells.quai"], "");
    assert!(!ok, "{out}");
    assert!(
        out.contains("&2  &1#\n    error: '&1#' is retired: the stored result of line 1 is '&1='"),
        "{out}"
    );
    assert!(
        out.contains("&3  &1=\n    Anna Karenina\n    Iliad"),
        "{out}"
    );
}

/// The rounded spellings keep the suffix inside the parentheses (the
/// user's ruling of 2026-11-25: "(=N) is &N … then (=N=) is clearly
/// the right choice for &N="): `(=N=)` the stored result, `(=N!)`
/// the line run again, with the relative forms and a pipe tail.
/// `(=_!)` was resolved to `(=7!)` and then read by nothing: the
/// session's head reader knew the sigil alone, and the engine
/// refused the bang on a pure fragment.
#[test]
fn the_rounded_twins_keep_the_suffix_inside() {
    let dir = scratch();
    let (out, err, ok) = quai(
        &dir,
        &[],
        "/books/*/price::\n(=1=)\n(=_=)\n(=-2=) @| sum\n(=1!)\n(=_!) @| count\n(=1)\n:quit\n",
    );
    assert!(ok, "{err}");
    assert_eq!(err.trim(), "", "{out}");
    let lines: Vec<&str> = out.lines().skip(1).collect();
    assert_eq!(
        lines,
        [
            "25", "18", // line 1
            "25", "18", // (=1=)
            "25", "18", // (=_=)
            "43", // (=-2=) @| sum
            "25", "18", // (=1!)
            "2",  // (=_!) @| count
            "25", "18", // (=1)
        ],
        "{out}"
    );
    // a notebook's cells
    std::fs::write(
        dir.join("cells.quai"),
        "    /books/*/title::\n\n    (=1=)\n\n    (=1!) @| count\n",
    )
    .unwrap();
    let (out, err, ok) = quai(&dir, &["--run", "cells.quai"], "");
    assert!(ok, "{out}\n{err}");
    assert!(
        out.contains("&2  (=1=)\n    Anna Karenina\n    Iliad"),
        "{out}"
    );
    assert!(out.contains("&3  (=1!) @| count\n    2"), "{out}");
}

/// A line that replayed a stored result has a result and no query, so
/// `&N` of it names nothing to run. It was "unknown fragment '&2'",
/// of a number the session had just given. The behaviour stays and
/// the line says why (the user's ruling of 2026-11-25): which line it
/// replayed, that `&1` runs the query and `&2=` gives the result.
#[test]
fn a_reference_to_a_replay_line_says_why_it_is_no_query() {
    let dir = scratch();
    let (out, err, ok) = quai(
        &dir,
        &[],
        "/books/*/price::\n&1=\n&2\n&_ @| count\n(=2) @| count\n&2=\n&2= @| sum\n:quit\n",
    );
    assert!(ok, "{err}");
    let why = "error: '&2' is no query: line 2 replayed the stored result of line 1; '&1' runs \
               that line's query again, '&2=' gives the result line 2 showed";
    assert_eq!(
        err.lines().collect::<Vec<_>>(),
        [why, why, why],
        "{err}\n{out}"
    );
    // the stored result of the replay line itself is there
    assert!(out.ends_with("25\n18\n43\n"), "{out}");
}

/// A cell that is a definition whose body names an earlier cell's
/// fragment is a definition, read with the session's definitions
/// before it as it is filed with them. (It did not parse alone, was
/// taken for a query and refused as one, "a query branch needs at
/// least one step or a projection"; the cell that used it then
/// knew no such fragment. The articles' review of 2026-11-26, A11.)
#[test]
fn a_definition_cell_may_name_an_earlier_cells_fragment() {
    let dir = scratch();
    std::fs::write(
        dir.join("cells.quai"),
        "    def &b: /books/*;\n\n    def &dear: &b[::price > 20];\n\n    &dear @| count\n\n    \
         def &cheap: /books/*[::price < 20];\n\n    &cheap::title\n",
    )
    .unwrap();
    let (out, err, ok) = quai(&dir, &["--run", "cells.quai"], "");
    assert!(ok, "{out}\n{err}");
    assert!(!out.contains("error"), "{out}");
    assert!(out.contains("&3  &dear @| count\n    1\n"), "{out}");
    assert!(out.contains("&5  &cheap::title\n    Iliad\n"), "{out}");
}
