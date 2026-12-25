//! A model over several mounts: a model node's properties are read
//! on the model's side and never handed to the mounts beneath (a
//! mount reads its index out of a node id; a model node's id
//! holds none).

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-model-mounts-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("books.csv"),
        "title,year,author\nThe Iliad,-750,1\nHamlet,1601,2\nTom Sawyer,1876,3\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("authors.csv"),
        "id,name,language\n1,Homer,Greek\n2,Shakespeare,English\n3,Twain,English\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("lib.model"),
        "node /library/book: /books/*;\n\
         node /writers/author: /authors/*;\n\
         ref /books/*::author --> /writers/author[::id = $];\n\
         trait <classic>: [::year < 1800];\n\
         trait <greek>: book[->author::language = \"Greek\"];\n",
    )
    .unwrap();
    dir
}

fn qua(dir: &Path, query: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args([
            "--model",
            "lib.model",
            query,
            "books=books.csv",
            "authors=authors.csv",
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{query}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

#[test]
fn a_model_node_reads_its_properties_over_mounts() {
    let dir = fixture("props");
    assert_eq!(qua(&dir, "//book<classic>::title"), "The Iliad\nHamlet");
    assert_eq!(qua(&dir, "//book<greek>::title"), "The Iliad");
    assert_eq!(qua(&dir, "//book[::year > 1800]::title"), "Tom Sawyer");
    // a base node under the same model keeps its mount's metadata
    assert_eq!(qua(&dir, "/books/* @| count"), "3");
}

/// A model that `use`s another, called by a relative path from
/// another directory: the used model's mounts are found beside it.
#[test]
fn a_used_models_mounts_are_found_from_any_directory() {
    let dir = fixture("use");
    let lib = dir.join("lib");
    std::fs::create_dir_all(lib.join("data")).unwrap();
    std::fs::copy(dir.join("books.csv"), lib.join("data/books.csv")).unwrap();
    std::fs::write(
        lib.join("data/catalogue.model"),
        "mount books=books.csv;\nnode /library/book: /books/*;\n",
    )
    .unwrap();
    std::fs::write(
        lib.join("same.model"),
        "use data/catalogue.model;\ntrait <classic>: [::year < 1800];\n",
    )
    .unwrap();
    std::fs::write(
        lib.join("data/beside.model"),
        "use catalogue.model;\ntrait <classic>: [::year < 1800];\n",
    )
    .unwrap();
    let run = |cwd: &Path, model: &str| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
            .env("QUARB_LOCALE", "C")
            .current_dir(cwd)
            .args(["--model", model, "//book<classic>::title"])
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{model}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    let want = "The Iliad\nHamlet";
    // beside the used model, one directory up, two up, and from inside
    assert_eq!(run(&dir, "lib/data/beside.model"), want);
    assert_eq!(run(&lib, "data/beside.model"), want);
    assert_eq!(run(&lib.join("data"), "beside.model"), want);
    // a used model in a subdirectory of the using one
    assert_eq!(run(&dir, "lib/same.model"), want);
    assert_eq!(run(&lib, "same.model"), want);
    assert_eq!(run(&lib.join("data"), "../same.model"), want);
}

/// A mount name is an identifier, and an identifier admits a dot:
/// `mount library.json=…` names its mount `library.json`. The
/// statement's name is carried as written; the command line's
/// `NAME=TARGET` reading is narrower (so that `a=b.json` can be a
/// file) and took the statement's name for a file name.
/// A mount's name is one a bare path step spells, on the command
/// line as in a model (the user's ruling of 2026-12-01): `a--b`
/// mounted, and `/a--b/…` never reached it, a step reading the text
/// as an edge. Refused by name under its code, before anything opens.
#[test]
fn a_named_target_under_a_name_no_step_spells_is_refused() {
    let dir = fixture("oddname");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(&dir)
        .args(["/*", "a--b=books.csv", "authors=authors.csv"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{err}");
    assert!(
        err.contains("error MOUNT_NAME (mount): mount 'a--b': no bare path step spells 'a--b'"),
        "{err}"
    );
    assert!(
        err.contains("('data=books.csv', read as '/data/…')"),
        "{err}"
    );
    // and in a model's statement, where the refusal is the model's
    std::fs::write(dir.join("odd.model"), "mount a--b=books.csv;\n").unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(&dir)
        .args(["--model", "odd.model", "/*"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{err}");
    assert!(
        err.contains(
            "error MOUNT_NAME (mount): parsing model odd.model: mount 'a--b': no bare path step \
             spells 'a--b' (a step reads that text as something else)"
        ),
        "{err}"
    );
    assert!(
        err.contains("Give a plain name: qua man MOUNT_NAME"),
        "{err}"
    );
}

#[test]
fn a_model_mount_keeps_a_name_with_a_dot() {
    let dir = fixture("dotted");
    std::fs::write(
        dir.join("shelf.model"),
        "mount books.csv=books.csv;\nmount writers-1.0=authors.csv;\n",
    )
    .unwrap();
    let run = |query: &str| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
            .env("QUARB_LOCALE", "C")
            .current_dir(&dir)
            .args(["--model", "shelf.model", query])
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{query}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    // in the order the model states them (the review of 2026-11-23:
    // they stood last first, where a session has them as stated)
    assert_eq!(run("/* | :name"), "books.csv\nwriters-1.0");
    assert_eq!(run("/books.csv/row[1]::title"), "The Iliad");
    assert_eq!(run("/writers-1.0/row[3]::name"), "Twain");
    // on the command line the same spelling is the same mount
    // string (the rulings of 2026-12-01: one rule for a name
    // wherever it is written; it named a file there, the command
    // line taking a narrower set of names)
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .current_dir(&dir)
        .args(["/* | :name", "books.csv=books.csv"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "books.csv");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A constructor over an earlier derived container (spec: Node
/// Constructors, "Constructors may reference earlier derived
/// containers as well as the base"): its members are the members
/// they are there, the base node each aliases or the value it
/// holds. The scratch view's own node went on as a node of the
/// base: over two mounts the mount read its index out of it and
/// panicked ("index out of bounds: the len is 2 but the index is
/// 127", lang's finding of 2026-11-29), and over one source the
/// container had its count and every read of a member was null.
#[test]
fn a_constructor_over_an_earlier_container_holds_its_members() {
    let dir = fixture("chained");
    std::fs::write(
        dir.join("lib.model"),
        "node /library/book: /books/*;\n\
         node /classics/classic: /library/*[::year < 1800];\n\
         node /tongues/tongue: /authors/*::language @| unique;\n\
         node /spoken/language: /tongues/*;\n",
    )
    .unwrap();
    assert_eq!(qua(&dir, "/classics/classic @| count"), "2");
    // an aliased node reads as the row it aliases, two containers on
    assert_eq!(qua(&dir, "/classics/classic::title"), "The Iliad\nHamlet");
    assert_eq!(
        qua(&dir, "/classics/classic | %(::title; ::year)"),
        "%(title = \"The Iliad\"; year = \"-750\")\n%(title = \"Hamlet\"; year = \"1601\")"
    );
    // an elevated value is the value
    assert_eq!(qua(&dir, "/spoken/language::"), "Greek\nEnglish");
    assert_eq!(qua(&dir, "/spoken/* @| count"), "2");
}

/// An aliased node holds everything its source holds (spec:
/// Elevation and aliasing, "because it is the source under a role,
/// never a copy"), so its whole record is the source's (Tables and
/// Reshapes: "On a node, `| %` is the record of its properties").
/// It listed no properties: `| %` on an aliased row answered the
/// empty record where each read by name answered the cell (lang's
/// reading, 2026-11-29). An elevated value has no named properties.
#[test]
fn an_aliased_row_gives_its_sources_record() {
    let dir = fixture("record");
    std::fs::write(
        dir.join("lib.model"),
        "node /library/book: /books/*;\n\
         node /classics/classic: /library/*[::year < 1800];\n\
         node /tongues/tongue: /authors/*::language @| unique;\n",
    )
    .unwrap();
    let row = r#"%(title = "The Iliad"; year = "-750"; author = "1")"#;
    assert_eq!(qua(&dir, "/books/*[1] | %"), row);
    assert_eq!(qua(&dir, "/library/book[1] | %"), row);
    assert_eq!(qua(&dir, "/classics/classic[1] | %"), row);
    assert_eq!(
        qua(&dir, "/library/book[1] | :props"),
        "@(::title; ::year; ::author)"
    );
    // (the default projection is the property with the empty name, the
    // user's ruling of 2026-12-22 on the digests, AT3: a record holds it)
    assert_eq!(qua(&dir, "/tongues/tongue[1] | %"), r#"%("" = "Greek")"#);
}
