//! The user's rulings of 2026-12-16 under AS253: an operation
//! written as one word is refused naming the spaced form, in two
//! places (IM17), and a key glued to a regula that holds a node is
//! refused as the piped read is (AS175).

fn run(args: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let text = |b: Vec<u8>| String::from_utf8(b).unwrap().trim_end().to_string();
    (out.status.success(), text(out.stdout), text(out.stderr))
}

fn answer(args: &[&str]) -> String {
    let (success, out, err) = run(args);
    assert!(success, "{args:?}: {err}");
    out
}

fn refusal(args: &[&str]) -> String {
    let (success, out, err) = run(args);
    assert!(!success, "{args:?} answered {out}");
    err
}

/// A file of two books under this test's own name.
fn books(tag: &str) -> (std::path::PathBuf, String) {
    let dir = std::env::temp_dir().join(format!("qua-1216-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("books.json");
    std::fs::write(
        &file,
        r#"{"books": [
  {"title": "Tom Sawyer", "isbn": "978-0", "form": "10-K", "n": 2},
  {"title": "Iliad", "isbn": "978-1", "form": "8vo", "n": 24}
]}"#,
    )
    .unwrap();
    let shown = file.display().to_string();
    (dir, shown)
}

#[test]
fn an_operation_in_one_word_is_refused_with_the_spaced_form() {
    let (dir, file) = books("refused");
    for (q, op, spaced) in [
        // the whole expression, piped or not, in a group or not
        ("= 5-3", '-', "5 - 3"),
        ("= 2*3", '*', "2 * 3"),
        ("= 5+3", '+', "5 + 3"),
        ("= 5.5-3", '-', "5.5 - 3"),
        ("= -5-3", '-', "-5 - 3"),
        ("= (5-3)", '-', "5 - 3"),
        ("= 5-3 | type", '-', "5 - 3"),
        ("= 2025-1234 | type", '-', "2025 - 1234"),
        // an operand of an arithmetic operator, on either side
        ("= 5-3 + 1", '-', "5 - 3"),
        ("= 1 + 5-3", '-', "5 - 3"),
        ("= 5-3 * 2", '-', "5 - 3"),
        ("= 5 * 2+1", '+', "2 + 1"),
        ("= 6 / 2-1", '-', "2 - 1"),
        ("= 6 div 2-1", '-', "2 - 1"),
        ("= 6 idiv 2-1", '-', "2 - 1"),
        ("= 6 mod 2+1", '+', "2 + 1"),
        ("= 5-3 -. 1", '-', "5 - 3"),
        ("= (5-3) * 2", '-', "5 - 3"),
        // of the sign
        ("= -(5-3)", '-', "5 - 3"),
        // where a stage opens with the operator
        ("= 7 | + 5-3", '-', "5 - 3"),
        ("= 7 | * 2+1", '+', "2 + 1"),
        // in a field and in a condition
        ("/books/* | %(x = ::n + 5-3)", '-', "5 - 3"),
        ("/books/*[::n * 2+1 > 3]::title", '+', "2 + 1"),
    ] {
        let e = refusal(&[q, &file]);
        assert!(
            e.contains(&format!(
                "'{op}' is an operator and takes a space on both sides: write '{spaced}'"
            )),
            "{q}: {e}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn everywhere_else_the_word_is_the_text_it_was() {
    let (dir, file) = books("texts");
    for (q, said) in [
        // a comparison's side
        ("/books/*[::isbn = 978-0]::title", "Tom Sawyer"),
        ("/books/*[::form = 10-K]::title", "Tom Sawyer"),
        ("= 5-3 > 1", "false"),
        // a side of `++`, a default, a branch
        (r#"= 5-3 ++ "x""#, "5-3x"),
        ("= 5-3 ?? 0", "5-3"),
        ("= true ? 5-3 : 0", "5-3"),
        // an item
        ("= @(5-3; 1) | $_[1]", "5-3"),
        // a quoted one
        (r#"= "5-3""#, "5-3"),
        (r#"= "5-3" + 1"#, "null"),
        // a literal of the language
        ("= 2025-10 | type", "period"),
        ("= 2024-01-05 | type", "instant"),
        ("= 2.5e-3", "0.0025"),
        // no number on one side
        ("= 10-K", "10-K"),
        // the spaced forms
        ("= 5 - 3", "2"),
        ("= (5 - 3) * 2", "4"),
    ] {
        assert_eq!(answer(&[q, &file]), said, "{q}");
    }
    // an option's value (`u` stands for the machine's own commands,
    // so the query is read and not run)
    assert_eq!(
        answer(&["--expand", r#"= "Odyssey" | u:cut(-c=1-3)"#]),
        r#"= "Odyssey" | u:cut(-c="1-3")"#
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_key_glued_to_a_held_node_is_refused_as_the_piped_read_is() {
    let (dir, file) = books("held");
    let piped = refusal(&["/books/* | .m | $.m | :nokey", &file]);
    assert!(piped.contains("':nokey' is no core field"), "{piped}");
    assert_eq!(refusal(&["/books/* | .m | $.m:nokey", &file]), piped);
    // a core field reads the node, and a record its own field
    assert_eq!(answer(&["/books/* | .m | $.m:name", &file]), "1\n2");
    assert_eq!(
        answer(&["/books/* | .m(%(t = ::title)) | $.m:t", &file]),
        "Tom Sawyer\nIliad"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// `?schema=NAME` on a DuckDB file (AS140 (iii)): the file is read in
/// the schema the mount names, by the scan, by a pushed plan and
/// under a mount's name alike. A schema the file does not have is
/// refused, naming the ones it has, and a source that is no such
/// database refuses the option.
#[test]
fn a_duckdb_file_is_read_in_the_schema_the_mount_names() {
    let dir = std::env::temp_dir().join(format!("qua-1216-{}-schema", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    {
        let db = duckdb::Connection::open(dir.join("shop.duckdb")).unwrap();
        db.execute_batch(
            "CREATE TABLE books (id INTEGER PRIMARY KEY, title VARCHAR);
             INSERT INTO books VALUES (1, 'Iliad'), (2, 'Odyssey');
             CREATE SCHEMA archive;
             CREATE TABLE archive.shelves (id INTEGER PRIMARY KEY, room VARCHAR);
             CREATE TABLE archive.scrolls (id INTEGER PRIMARY KEY, title VARCHAR,
                                           shelf INTEGER REFERENCES archive.shelves(id));
             CREATE TABLE archive.books (id INTEGER PRIMARY KEY, title VARCHAR, lines INTEGER);
             INSERT INTO archive.shelves VALUES (1, 'east room'), (2, 'north room');
             INSERT INTO archive.scrolls VALUES (1, 'Histories', 1), (2, 'Elements', 2);
             INSERT INTO archive.books VALUES (1, 'Aeneid', 9896), (2, 'Metamorphoses', 11995);",
        )
        .unwrap();
        let lite = rusqlite::Connection::open(dir.join("lib.db")).unwrap();
        lite.execute_batch("CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT);")
            .unwrap();
    }
    std::fs::write(dir.join("shelf.json"), r#"{"books": []}"#).unwrap();
    let run = |args: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
            .env("QUARB_LOCALE", "C")
            .current_dir(&dir)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let text = |b: Vec<u8>| String::from_utf8(b).unwrap().trim_end().to_string();
        (out.status.success(), text(out.stdout), text(out.stderr))
    };
    let good = |args: &[&str]| {
        let (success, out, err) = run(args);
        assert!(success, "{args:?}: {err}");
        (out, err)
    };
    let archive = "shop.duckdb?schema=archive";
    // with no schema named, `main`
    assert_eq!(good(&["/* | :name", "shop.duckdb"]).0, "books");
    assert_eq!(
        good(&["/books/*::title", "shop.duckdb"]).0,
        "Iliad\nOdyssey"
    );
    // the schema named
    assert_eq!(good(&["/* | :name", archive]).0, "books\nscrolls\nshelves");
    assert_eq!(
        good(&["/books/*::title", archive]).0,
        "Aeneid\nMetamorphoses"
    );
    assert_eq!(
        good(&["/scrolls/*::shelf-->::room", archive]).0,
        "east room\nnorth room"
    );
    // a pushed plan reads it too, and answers as the scan
    let (sum, told) = good(&["--diagnostics=info", "/books/*::lines @| sum", archive]);
    assert_eq!(sum, "21891");
    assert!(
        told.contains("SELECT SUM(books.lines) FROM books"),
        "{told}"
    );
    assert_eq!(
        good(&["--no-pushdown", "/books/*::lines @| sum", archive]).0,
        "21891"
    );
    // under a mount's name
    assert_eq!(
        good(&[
            "/lib/shelves/1<--(::shelf)::title",
            "lib=shop.duckdb?schema=archive"
        ])
        .0,
        "Histories"
    );
    // a schema the file does not have
    let (success, _, err) = run(&["/* | :name", "shop.duckdb?schema=archiv"]);
    assert!(!success);
    assert!(
        err.contains("schema=archiv: the database has no such schema (its schemas: archive, main)"),
        "{err}"
    );
    // a source that has no schema to name
    for target in ["lib.db?schema=archive", "shelf.json?schema=archive"] {
        let (success, _, err) = run(&["/* | :name", target]);
        assert!(!success, "{target}");
        assert!(
            err.contains("schema= names the schema a database is read in"),
            "{target}: {err}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// An error that quotes a target it did not know for one prints no
/// password: a PostgreSQL target in the keyword form, read as a
/// mount's name and a file, was quoted whole.
#[test]
fn a_password_in_a_quoted_target_is_masked() {
    let (success, out, err) = run(&[
        "/books/*",
        "host=localhost port=1 password='iliad' dbname=shop",
    ]);
    assert!(!success, "{out}");
    assert!(err.contains("password=***"), "{err}");
    assert!(!err.contains("iliad"), "{err}");
}
