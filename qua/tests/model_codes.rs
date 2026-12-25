//! A model's refusals bear codes (the user's rulings of 2026-12-01:
//! "there should be many possible model parsing errors, a single
//! MODEL is too coarse"). Every refusal of a model printed as a plain
//! `Error: parsing model FILE: …` with no code and no door to a
//! remedy. Each is now told as the engine's diagnostic line, under
//! the word of its reason and with the statement as its site; a
//! refusal that carries another error inside bears that error's
//! code; a file that cannot be read stays a plain line.

use std::path::{Path, PathBuf};

fn dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-model-codes-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("books.csv"),
        "title,year,author\nLa divina commedia,1320,1\nDon Quixote,1605,2\n",
    )
    .unwrap();
    dir
}

/// qua's error stream for `args`, which must fail.
fn refused(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(!out.status.success(), "{args:?} answered: {err}");
    err
}

fn model(dir: &Path, text: &str) -> String {
    std::fs::write(dir.join("m.model"), text).unwrap();
    refused(dir, &["--model", "m.model", "/*", "books=books.csv"])
}

#[test]
fn a_malformed_statement_is_model_syntax() {
    let d = dir("syntax");
    let e = model(&d, "mount ;\n");
    assert!(
        e.starts_with(
            "error MODEL_SYNTAX (mount): parsing model m.model: mount names no source: write \
             a mount string, 'mount lib=shelf.json;'"
        ),
        "{e}"
    );
    assert!(
        e.contains("Correct the statement: qua man MODEL_SYNTAX"),
        "{e}"
    );
    // the colon statement of 0.75, retired in 0.76: refused with
    // the line that replaces it
    let e = model(&d, "mount lib: books.csv;\n");
    assert!(
        e.starts_with(
            "error MODEL_SYNTAX (mount): parsing model m.model: the mount statement takes \
             mount strings since 0.76, a name and its target joined by '=': write 'mount \
             lib=books.csv;' (it was 'mount lib: books.csv;')"
        ),
        "{e}"
    );
    // a statement of another word, its own site
    let e = model(&d, "trait old: [::year < 1800];\n");
    assert!(
        e.starts_with("error MODEL_SYNTAX (trait): parsing model m.model: trait needs"),
        "{e}"
    );
    // a word that is no statement
    let e = model(&d, "shelve /a/b: /x;\n");
    assert!(
        e.starts_with("error MODEL_SYNTAX (model): parsing model m.model: unknown model statement"),
        "{e}"
    );
}

#[test]
fn each_reason_has_its_word() {
    let d = dir("words");
    let e = model(&d, "mount a=books.csv;\nmount a=books.csv;\n");
    assert!(
        e.starts_with(
            "error DECLARED_TWICE (mount): parsing model m.model: mount 'a' is already declared"
        ),
        "{e}"
    );
    assert!(e.contains("Keep one: qua man DECLARED_TWICE"), "{e}");
    let e = model(&d, "mount a--b=books.csv;\n");
    assert!(
        e.starts_with("error MOUNT_NAME (mount): parsing model m.model: mount 'a--b': no bare"),
        "{e}"
    );
    assert!(e.contains("Give a plain name: qua man MOUNT_NAME"), "{e}");
    // in a model a source has a name, or it is the apex mount and
    // stands alone: a nameless mount beside another, and a source
    // given on the command line beside a model's apex
    let e = model(&d, "mount books.csv authors=books.csv;\n");
    assert!(
        e.starts_with(
            "error APEX_NOT_ALONE (mount): parsing model m.model: a model's mount with no name \
             is its apex mount and stands alone: 'books.csv' has 'authors=books.csv' beside it"
        ),
        "{e}"
    );
    assert!(
        e.contains("Name the sources: qua man APEX_NOT_ALONE"),
        "{e}"
    );
    let e = model(&d, "mount books.csv;\n");
    assert!(
        e.starts_with(
            "error APEX_NOT_ALONE (mount): model m.model mounts 'books.csv' at the root (its \
             apex mount), and 'books=books.csv' is given beside it"
        ),
        "{e}"
    );
    let e = model(&d, "trait <json>: [::year < 1800];\n");
    assert!(
        e.starts_with("error NAME_TAKEN (trait): parsing model m.model: trait <json>"),
        "{e}"
    );
    // a measure the graph library does not have (it loaded, and the
    // declaration did nothing)
    let e = model(&d, "graph /books/* (->*) { pagerank; nosuchmeasure; }\n");
    assert!(
        e.starts_with(
            "error UNKNOWN_MEASURE (graph): parsing model m.model: graph: 'nosuchmeasure' is no \
             measure of the graph library; its measures: pagerank, distance, kcore, betweenness, "
        ),
        "{e}"
    );
    assert!(e.contains("Name a measure: qua man UNKNOWN_MEASURE"), "{e}");
    // a derived container named as a child the root holds already: a
    // mounted source here (it loaded, and a step by the name answered
    // the source's nodes and the container's together)
    let e = model(&d, "node /books/title: /books/row;\n");
    assert!(
        e.starts_with(
            "error NAME_TAKEN (node): reading the model: node /books/title: the root holds \
             'books' already, a mounted source; a derived container takes a name the root does \
             not hold"
        ),
        "{e}"
    );
    assert!(e.contains("Take another name: qua man NAME_TAKEN"), "{e}");
    // what only the source can tell is told when the model is held
    // against it, under the same family
    let e = model(&d, "ref /books/*::author --> /nowhere/*[::id = $];\n");
    assert!(
        e.starts_with("error UNKNOWN_TARGET (ref): reading the model: ref target"),
        "{e}"
    );
    assert!(
        e.contains("Name what is there: qua man UNKNOWN_TARGET"),
        "{e}"
    );
}

#[test]
fn a_circle_of_use_statements_is_told_where_it_closes() {
    let d = dir("cycle");
    std::fs::write(d.join("n.model"), "use m.model;\n").unwrap();
    let e = model(&d, "use n.model;\n");
    assert!(
        e.starts_with(
            "error USE_CYCLE (use): parsing model m.model: use n.model: use m.model: the model \
             includes itself"
        ),
        "{e}"
    );
    assert!(e.contains("Break the circle: qua man USE_CYCLE"), "{e}");
}

#[test]
fn an_error_inside_keeps_its_own_code() {
    let d = dir("inner");
    // the engine's refusal of a trait's step: the engine's code,
    // the statement as the site
    let e = model(&d, "trait <old>: [::year <];\n");
    assert!(
        e.starts_with("error SYNTAX (trait): parsing model m.model: trait <old>: "),
        "{e}"
    );
    assert!(!e.contains("MODEL_SYNTAX"), "{e}");
}

/// A model that cannot be opened or read is a file the run names
/// and cannot open: SOURCE_NOT_OPENED at the model, and a model that
/// a model uses the same (the user's ruling of 2026-12-23 on L114,
/// "(a)"). Both printed with no code, "Error: parsing model
/// absent.model: reading absent.model: No such file or directory (os
/// error 2)".
#[test]
fn a_model_that_cannot_be_read_is_a_source_not_opened() {
    let d = dir("plain");
    let e = model(&d, "use nosuch.model;\n");
    assert_eq!(
        e.trim_end(),
        "error SOURCE_NOT_OPENED (model): model 'nosuch.model' of a 'use' statement: reading \
         nosuch.model: No such file or directory (os error 2). Check the source: qua man \
         SOURCE_NOT_OPENED"
    );
    let e = refused(&d, &["--model", "absent.model", "/*", "books=books.csv"]);
    assert_eq!(
        e.trim_end(),
        "error SOURCE_NOT_OPENED (model): model 'absent.model': No such file or directory (os \
         error 2). Check the source: qua man SOURCE_NOT_OPENED"
    );
}

#[test]
fn the_manual_has_a_page_for_each_word() {
    for code in [
        "MODEL_SYNTAX",
        "DECLARED_TWICE",
        "NAME_TAKEN",
        "USE_CYCLE",
        "DECLARED_LATER",
        "UNKNOWN_TARGET",
        "UNKNOWN_UNIT",
        "UNKNOWN_MEASURE",
        "EDGE_WITHOUT_REF",
        "WEIGHT_DIMENSION",
        "NOT_A_POTENTIAL",
        "LABEL_NOT_TEXT",
        "MOUNT_NAME",
    ] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
            .env("QUARB_LOCALE", "C")
            .args(["man", code])
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let page = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{code}");
        // (a word may have a warning's row of the query's too, which
        // the page prints first: UNKNOWN_UNIT, UNKNOWN_PROPERTY)
        assert!(page.contains(&format!("{code} — error, engine")), "{page}");
    }
}

/// A source mounted under a name the root holds already is refused
/// under NAME_TAKEN, in the words of a model's refusal of a container
/// so named: a model's mount and a command line's source, two sources
/// of the command line, two files whose names give one name. (It read
/// "input 'lib=…' mounts as 'lib', colliding with an earlier input of
/// the same name; give one an explicit alias", under no code.)
#[test]
fn a_name_the_root_holds_is_not_mounted_twice() {
    let d = dir("taken");
    std::fs::create_dir_all(d.join("old")).unwrap();
    std::fs::copy(d.join("books.csv"), d.join("old/books.csv")).unwrap();
    std::fs::write(d.join("m.model"), "mount books=books.csv;\n").unwrap();
    assert_eq!(
        refused(&d, &["--model", "m.model", "/*", "books=old/books.csv"]).trim_end(),
        "error NAME_TAKEN (mount): mount 'books=old/books.csv': the root holds 'books' \
         already, the model's mount 'books=books.csv'; two sources do not share a name: mount \
         one under another, 'NAME=TARGET'. Take another name: qua man NAME_TAKEN"
    );
    assert_eq!(
        refused(&d, &["/*", "b=books.csv", "b=old/books.csv"]).trim_end(),
        "error NAME_TAKEN (mount): mount 'b=old/books.csv': the root holds 'b' already, the \
         source 'b=books.csv'; two sources do not share a name: mount one under another, \
         'NAME=TARGET'. Take another name: qua man NAME_TAKEN"
    );
    // two files whose names give the one name
    assert_eq!(
        refused(&d, &["/*", "books.csv", "old/books.csv"]).trim_end(),
        "error NAME_TAKEN (mount): mount 'old/books.csv': the root holds 'books' already, the \
         source 'books.csv'; two sources do not share a name: mount one under another, \
         'NAME=TARGET'. Take another name: qua man NAME_TAKEN"
    );
    let _ = std::fs::remove_dir_all(&d);
}
