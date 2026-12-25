//! A statement of the model grammar on a session's line, and
//! `unmount` under a model's reference (the user's rulings of
//! 2026-12-22).
//!
//! IM107, "Agreed, (a)": a line that opens with a model statement is
//! a model cell, as a notebook's cell is. `unit cubit = 0.45 m;` was
//! refused as a query, "expected a navigation operator before
//! 'unit'", so a session could mount a source and could not declare
//! a unit for it.
//!
//! IM108, "agreed, (a)": `unmount` is refused where it would leave a
//! declaration of the session's model with no target, the source
//! that a `ref` points to. The line was taken, and every line after
//! it was refused under UNKNOWN_TARGET until the source was mounted
//! again, a calculation among them. A source that no declaration
//! points to leaves as before, the reference's own side too.
//!
//! Every text held here is what the tool printed when the work was
//! built.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quai-model-line-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("books.json"),
        r#"{"books": [{"title": "Iliad", "author": "Homer"}, {"title": "Histories", "author": "Herodotus"}]}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("authors.csv"),
        "name,land\nHomer,Ionia\nHerodotus,Caria\n",
    )
    .unwrap();
    std::fs::write(dir.join("authors2.csv"), "name,land\nHomer,Chios\n").unwrap();
    std::fs::write(dir.join("notes.json"), r#"{"note": "Sing, goddess."}"#).unwrap();
    dir
}

/// A session over `sources`, fed `lines`: what it printed after its
/// first line (the banner), what it said on the standard error, and
/// how it ended.
fn quai(dir: &Path, sources: &[&str], lines: &str) -> (Vec<String>, String, bool) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_quai"))
        .args(sources)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("HOME", dir)
        .env("QUARB_LOCALE", "C")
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
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .skip(1)
            .map(str::to_string)
            .collect(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

const REF: &str = "ref /books/books/*::author --> /authors/row[::name = $];";

#[test]
fn a_unit_declared_on_a_line_holds_for_the_lines_after() {
    let d = scratch("unit");
    let (out, err, ok) = quai(
        &d,
        &["books.json"],
        "unit cubit = 0.45 m;\n= 4_cubit | convert(m)\n/books/* @| count\n:quit\n",
    );
    assert!(ok, "{err}");
    assert_eq!(err, "");
    assert_eq!(out, ["1.8_m", "2"]);
    // with no source at all
    let (out, err, ok) = quai(
        &d,
        &[],
        "unit cubit = 0.45 m;\n= 4_cubit | convert(m)\n:quit\n",
    );
    assert!(ok, "{err}");
    assert_eq!(err, "");
    assert_eq!(out, ["1.8_m"]);
}

#[test]
fn a_reference_declared_on_a_line_is_followed() {
    let d = scratch("ref");
    let (out, err, ok) = quai(
        &d,
        &["books=books.json", "authors=authors.csv"],
        &format!("{REF}\n/books/books/*::author-->::land\n:quit\n"),
    );
    assert!(ok, "{err}");
    assert_eq!(err, "");
    assert_eq!(out, ["Ionia", "Caria"]);
}

#[test]
fn a_statement_the_model_refuses_leaves_the_session_as_it_was() {
    let d = scratch("refused");
    // a statement that does not read, in the model's words
    let (out, err, ok) = quai(&d, &["books.json"], "unit = ;\n= 1 + 1\n:quit\n");
    assert!(ok, "{err}");
    assert_eq!(
        err,
        "error MODEL_SYNTAX (unit): unit names are letters or currency symbols, separated by \
         commas, a prefix alias ending in '-': 'unit ='. Correct the statement: man MODEL_SYNTAX"
    );
    assert_eq!(out, ["2"]);
    // a reference whose target no source holds: refused where it is
    // applied, and the lines after it run
    let (out, err, ok) = quai(
        &d,
        &["books=books.json", "notes=notes.json"],
        &format!("{REF}\n= 1 + 1\n/books/books/* @| count\n:quit\n"),
    );
    assert!(ok, "{err}");
    assert_eq!(
        err,
        "error UNKNOWN_TARGET (ref): reading the model: ref target 'authors' names nothing: no \
         'node /authors/…' statement declares that container and the source has no root-level \
         'authors' (ref /books/books/*::author --> /authors/row). Name what is there: man \
         UNKNOWN_TARGET"
    );
    assert_eq!(out, ["2", "2"]);
}

#[test]
fn a_line_that_opens_with_a_path_is_a_query_as_before() {
    let d = scratch("query");
    std::fs::write(
        d.join("words.json"),
        r#"{"unit": {"x": 1}, "ref": {"x": 2}}"#,
    )
    .unwrap();
    let (out, err, ok) = quai(&d, &["words.json"], "/unit::x\n/ref::x\n:quit\n");
    assert!(ok, "{err}");
    assert_eq!(err, "");
    assert_eq!(out, ["1", "2"]);
}

#[test]
fn unmount_is_refused_for_the_target_of_a_reference() {
    let d = scratch("unmount");
    let (out, err, ok) = quai(
        &d,
        &[
            "books=books.json",
            "authors=authors.csv",
            "notes=notes.json",
        ],
        &format!(
            "{REF}\n\
             unmount notes\n\
             unmount authors\n\
             = 1 + 1\n\
             /books/books/*::author-->::land\n\
             mount authors=authors2.csv\n\
             /books/books/*[1]::author-->::land\n\
             unmount books\n\
             = 1 + 1\n\
             :quit\n"
        ),
    );
    assert!(ok, "{err}");
    assert_eq!(
        err,
        "error: /authors is the target of a declaration of the session's model, 'ref \
         /books/books/*::author --> /authors/row', and stays mounted; another source is put \
         at such a name by a mount under it, 'mount NAME=TARGET'"
    );
    assert_eq!(
        out,
        [
            // a source that no declaration points to leaves
            "unmounted: /notes; mounted: /books, /authors (read again: /books, /authors)",
            // (the refused `unmount authors` printed nothing here)
            "2",
            "Ionia",
            "Caria",
            // another source is put at the target's name
            "mounted: /books, /authors (read again: /books)",
            "warning MOUNT_REPLACED (authors=authors2.csv): /authors was 'authors.csv' and is \
             'authors2.csv' now: a mount under a name that stands takes that mount's place; \
             under another name both stand. Take another name: man MOUNT_REPLACED",
            "Chios",
            // the reference's own side leaves, and a calculation runs
            "unmounted: /books; mounted: /authors (read again: /authors)",
            "2",
        ]
    );
}
