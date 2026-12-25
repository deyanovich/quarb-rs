//! A command written alone in a parenthesis after the aggregation
//! pipe is the command (the user's ruling of 2026-12-23, L128:
//! "there should not be any difference between @| count and @|
//! (count), ever. The parens is a subcontext, which receives the
//! same input and returns the same output, so if there is any
//! difference that's a systemic problem that's still there").
//!
//! The grid: every reducer that leaves no node and every thread
//! command that keeps one, written both ways, `@| X` and `@| (X)`,
//! after the aggregation pipe and after a fold by a regula. A pair
//! agrees in the answer, in the node the thread stands on or its
//! lack (read by `::title` and by `$$_`), in the capsa, in the
//! origins under `--prov` and in what the run is told.
//!
//! Until 0.80 the parenthesis was an expression over the list of the
//! topics, on a thread that stood on the first node of the context:
//! `@| (last)` answered the last value on the first node, where
//! `@| last` keeps the last thread, and `@| (sort_by(::pages))` was
//! refused when parsed.

use std::path::{Path, PathBuf};

const SHELF_JSON: &str = r#"{"title": "Shelf", "books": [{"title": "Iliad", "genre": "epic", "pages": 704}, {"title": "Odyssey", "genre": "epic", "pages": 541}, {"title": "Emma", "genre": "novel", "pages": 474}]}
"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "quarb-parenthesis-command-{}-{tag}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("shelf.json"), SHELF_JSON).unwrap();
    dir
}

/// Standard output, standard error and whether the run succeeded.
fn qua(dir: &Path, flags: &[&str], query: &str) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .env_remove("QUARB_TRACK")
        .current_dir(dir)
        .args(flags)
        .args([query, "shelf.json"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

/// The commands of the grid, each with the path whose threads it is
/// given: a reducer the values it reduces, a thread command the
/// nodes or the values it chooses among.
const GRID: &[(&str, &str)] = &[
    // the reducers, which leave no node
    ("/books/*", "count"),
    ("/books/*::pages", "sum"),
    ("/books/*::pages", "min"),
    ("/books/*::pages", "max"),
    ("/books/*::pages", "mean"),
    ("/books/*::pages", "median"),
    ("/books/*::title", "join(\", \")"),
    // the thread commands, which keep their threads
    ("/books/*", "first"),
    ("/books/*", "last"),
    ("/books/*::title", "first"),
    ("/books/*::title", "last"),
    ("/books/*", "top(1; ::pages)"),
    ("/books/*", "max_by(::pages)"),
    ("/books/*", "min_by(::pages)"),
    ("/books/*", "sort_by(::pages)"),
    ("/books/*", "reverse"),
    ("/books/*::pages", "sort"),
    ("/books/*::genre", "unique"),
];

/// What is read of each form: the answer, the node the thread stands
/// on or its lack, the capsa, and the origins.
const READS: &[(&[&str], &str)] = &[
    (&[], ""),
    (&[], " | %(t = ::title; d = $$_)"),
    (&[], " | %."),
    (&["--reproducible", "--prov"], ""),
];

/// Every pair of the grid that differs: the two queries and what
/// each run printed, said and how it ended.
fn differing(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for (path, command) in GRID {
        for pipe in ["@|", "@|{.g}"] {
            // (a fold by a regula: the genre, filed on every thread)
            let head = match pipe {
                "@|" => path.to_string(),
                _ => match path.split_once("::") {
                    Some((nodes, property)) => format!("{nodes} | .g(::genre) | ::{property}"),
                    None => format!("{path} | .g(::genre)"),
                },
            };
            for (flags, read) in READS {
                let bare = format!("{head} {pipe} {command}{read}");
                let parenthesized = format!("{head} {pipe} ({command}){read}");
                let (a, b) = (qua(dir, flags, &bare), qua(dir, flags, &parenthesized));
                if a != b {
                    out.push(format!(
                        "{flags:?} {bare}\n    {a:?}\n  {parenthesized}\n    {b:?}"
                    ));
                }
            }
        }
    }
    out
}

#[test]
fn a_command_alone_in_a_parenthesis_is_the_command() {
    let d = fixture("grid");
    let differing = differing(&d);
    assert!(
        differing.is_empty(),
        "{} pairs differ:\n{}",
        differing.len(),
        differing.join("\n")
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The bodies of the second grid: a whole pipeline in a parenthesis,
/// which is a subcontext and answers a value.
const BODIES: &[&str] = &[
    "min_by(::pages) | ::title",
    "sort_by(::pages) | first",
    "::title | join(\", \")",
];

/// Every body whose value after the pipe, alone, as a field of the
/// record or as an item of the list, differs from the value the
/// aggregate push files of it: over the context, and over each
/// partition of a fold by the genre. The push files its value on
/// every thread, so it is read on the first thread of the context,
/// and of each partition.
fn bodies_differing(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for body in BODIES {
        for (push, pipe, one) in [
            (".s@", "@|", "@|"),
            (".s@{.::genre}", "@|{.::genre}", "@|{.genre}"),
        ] {
            let pushed = format!("/books/* | {push}({body}) {one} first | $.s");
            let a = qua(dir, &[], &pushed);
            // the parenthesis after the pipe, as a field of the
            // record there and as an item of the list there
            for piped in [
                format!("/books/* {pipe} ({body})"),
                format!("/books/* {pipe} %(s = ({body})) | :s"),
                format!("/books/* {pipe} @(({body})) | first"),
            ] {
                let b = qua(dir, &[], &piped);
                if a != b {
                    out.push(format!("{pushed}\n    {a:?}\n  {piped}\n    {b:?}"));
                }
            }
        }
    }
    out
}

/// The parenthesis after the aggregation pipe reads what the
/// aggregate push's body reads: both are fed the context as a whole,
/// or the partition, and answer the same value.
#[test]
fn the_parenthesis_after_the_pipe_reads_what_the_pushs_body_reads() {
    let d = fixture("bodies");
    let differing = bodies_differing(&d);
    assert!(
        differing.is_empty(),
        "{} bodies differ:\n{}",
        differing.len(),
        differing.join("\n")
    );
    let _ = std::fs::remove_dir_all(&d);
}
