//! The provenance layer written apart (spec: The Provenance Layer;
//! the user's rulings of 2026-12-07, AS122, AS127 and AS129): with
//! `--prov=FILE` the answer is printed as without the switch, in
//! whatever output form is asked, and FILE holds the layer in the
//! answer's own format and shape, each value replaced by its
//! provenance: the list of its entries where the format holds
//! structure, its line where a cell is a text. The query that reads a
//! datum in the answer reads its provenance in FILE.
//!
//! `--prov-fd=3 … 3> prov.csv` writes it to a descriptor the caller
//! opened: the third channel of a run, beside its result and its
//! diagnostics (ruling AS130). The table of mounts has no place in
//! the data's shape and goes to a sidecar (AS131).

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-mirror-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("lib.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE authors (id INTEGER PRIMARY KEY, name TEXT);
         CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT, year INTEGER,
                             author_id INTEGER REFERENCES authors(id));
         INSERT INTO authors VALUES (1, 'Homer'), (2, 'Voltaire');
         INSERT INTO books VALUES (1, 'The Iliad', -750, 1), (2, 'Candide', 1759, 2),
                                  (3, 'The Odyssey', -725, 1);",
    )
    .unwrap();
    dir
}

/// The digests that end the file of the table of mounts: the file
/// digest of the fixture's database, the SHA-256 of the file's bytes,
/// hashed here, and the seal, the digest of the provenance layer's own
/// file (`layer`), as the engine's reader of a file hashes it.
fn file_digests(dir: &Path, layer: &str) -> String {
    format!(
        "\"file-digests\": {{\"lib\": \"{}\"}}, \"provenance-digest\": \"{}\"",
        quarb::sha256_hex(&std::fs::read(dir.join("lib.db")).unwrap()),
        quarb::file_digest(&dir.join(layer)).unwrap()
    )
}

/// Standard output as it is, standard error trimmed, and whether the
/// run succeeded.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env_remove("QUARB_TRACK")
        .current_dir(dir)
        .arg("--reproducible")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

fn answer(dir: &Path, args: &[&str]) -> String {
    let (out, err, ok) = qua(dir, args);
    assert!(ok, "{args:?}: {err}");
    assert_eq!(err, "", "{args:?}");
    out
}

const RECORDS: &str = "/lib/books/* | %(t = ::title; y = ::year; n = 1)";
const EDGES: &str = "/lib/*/*[::id < 3] @| edges(->*)";

/// The asking changes nothing in the answer: with the layer written
/// apart the answer's stream is the plain run's, byte for byte, in
/// every output form.
#[test]
fn the_answer_is_printed_as_without_the_switch() {
    let d = fixture("answer");
    let queries = [
        RECORDS,
        "/lib/books/*::title",
        "/lib/books/*[..2]",
        // nodes among values: the branch of a union with no projector
        "/lib/books/*[..2] || /lib/authors/1::name",
        "/lib/books/*::year @| sum",
        EDGES,
        // a closing table command, which the tool draws
        "/lib/books/* | %(t = ::title; y = ::year) @| csv",
        "/lib/books/* | %(t = ::title; y = ::year) @| pretty",
    ];
    for form in [
        None,
        Some("--csv"),
        Some("--jsonl"),
        Some("--json"),
        Some("--pretty"),
    ] {
        for query in queries {
            let mut plain: Vec<&str> = form.into_iter().collect();
            plain.extend([query, "lib=lib.db"]);
            let mut apart: Vec<&str> = form.into_iter().collect();
            apart.extend(["--prov=prov.out", query, "lib=lib.db"]);
            assert_eq!(answer(&d, &apart), answer(&d, &plain), "{form:?} {query}");
            assert!(d.join("prov.out").is_file(), "{form:?} {query}");
        }
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// A CSV answer and its mirror: one header, a row for a row, and at
/// each cell the line of the datum at that cell. The query that
/// reads the datum reads its provenance.
#[test]
fn a_csv_mirror_reads_by_the_datas_query() {
    let d = fixture("csv");
    let data = answer(&d, &["--csv", "--prov=prov.csv", RECORDS, "lib=lib.db"]);
    std::fs::write(d.join("data.csv"), &data).unwrap();
    let mirror = std::fs::read_to_string(d.join("prov.csv")).unwrap();
    assert_eq!(data.lines().next(), Some("t,y,n"));
    assert_eq!(mirror.lines().next(), data.lines().next());
    assert_eq!(mirror.lines().count(), data.lines().count());
    // the second book, by one query in both files
    assert_eq!(answer(&d, &["/row[2]::t", "data.csv"]), "Candide\n");
    assert_eq!(
        answer(&d, &["/row[2]::t", "prov.csv"]),
        "?lib:/books/2::title#books/2\n"
    );
    assert_eq!(
        answer(&d, &["/row[2]::y", "prov.csv"]),
        "?lib:/books/2::year#books/2\n"
    );
    // a value read from nothing has no line: its cell is empty
    for row in mirror.lines().skip(1) {
        assert!(row.ends_with(','), "{row}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// A structured form holds, at each place, the list of the entry
/// records: a line of JSON Lines is an object with a list under each
/// field, and `--json` one array of them.
#[test]
fn a_structured_mirror_holds_the_entries() {
    let d = fixture("json");
    // (a digest is null in an entry of a run that asks for none)
    let entry = |table: &str, key: u8, field: &str| {
        format!(
            "{{\"source\": \"lib\", \"path\": \"/{table}/{key}\", \"field\": \"{field}\", \
             \"instant\": null, \"instant-from\": null, \"dpid\": \"{table}/{key}\", \
             \"node-digest\": null, \"ancestry-digest\": null, \"subtree-digest\": null, \
             \"claim\": null, \"count\": null, \"at-most\": null, \"query\": null}}"
        )
    };
    let data = answer(&d, &["--jsonl", "--prov=prov.jsonl", RECORDS, "lib=lib.db"]);
    let mirror = std::fs::read_to_string(d.join("prov.jsonl")).unwrap();
    assert_eq!(mirror.lines().count(), data.lines().count());
    assert_eq!(
        mirror.lines().nth(1),
        Some(
            format!(
                "{{\"t\": [{}], \"y\": [{}], \"n\": []}}",
                entry("books", 2, "title"),
                entry("books", 2, "year")
            )
            .as_str()
        )
    );
    // one document: an array of the same objects
    answer(&d, &["--json", "--prov=prov.json", RECORDS, "lib=lib.db"]);
    let mirror = std::fs::read_to_string(d.join("prov.json")).unwrap();
    assert!(
        mirror.starts_with(&format!(
            "[{{\"t\": [{}], \"y\": [{}], \"n\": []}}, ",
            entry("books", 1, "title"),
            entry("books", 1, "year")
        )),
        "{mirror}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A table that a command computed as a whole has one list, and every
/// cell of its mirror holds that list's line (ruling AS129): what a
/// cell read back in a query answers.
#[test]
fn every_cell_of_a_table_computed_whole_holds_the_tables_line() {
    let d = fixture("whole");
    let data = answer(&d, &["--csv", "--prov=prov.csv", EDGES, "lib=lib.db"]);
    let mirror = std::fs::read_to_string(d.join("prov.csv")).unwrap();
    assert_eq!(mirror.lines().next(), data.lines().next());
    assert_eq!(mirror.lines().count(), data.lines().count());
    let line = "?lib:/authors/1#authors/1;lib:/authors/2#authors/2;\
                lib:/books/1#books/1;lib:/books/2#books/2";
    let row = [line; 4].join(",");
    for got in mirror.lines().skip(1) {
        assert_eq!(got, row);
    }
    assert_eq!(
        answer(
            &d,
            &[
                &format!("{EDGES} | $_[2]:target | :%provenance:text"),
                "lib=lib.db"
            ]
        ),
        format!("{line}\n")
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The third channel (ruling AS130): `--prov-fd=3` writes the mirror
/// to a descriptor that the caller opened, and the answer goes to
/// standard output as ever. The descriptor's path does the same as a
/// file's name, `--prov=/dev/fd/3`.
#[cfg(unix)]
#[test]
fn a_descriptor_takes_the_mirror() {
    let d = fixture("descriptor");
    let out = std::process::Command::new("sh")
        .env("QUARB_LOCALE", "C")
        .env_remove("QUARB_TRACK")
        .env("QUA", env!("CARGO_BIN_EXE_qua"))
        .env("QUERY", RECORDS)
        .current_dir(&d)
        .args([
            "-c",
            "\"$QUA\" --reproducible --csv --prov-fd=3 \"$QUERY\" lib=lib.db \
             > data.csv 3> prov.csv",
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let data = std::fs::read_to_string(d.join("data.csv")).unwrap();
    let mirror = std::fs::read_to_string(d.join("prov.csv")).unwrap();
    assert_eq!(
        data,
        answer(&d, &["--csv", RECORDS, "lib=lib.db"]),
        "the answer"
    );
    assert_eq!(mirror.lines().next(), Some("t,y,n"));
    assert_eq!(mirror.lines().count(), data.lines().count());
    assert!(mirror.contains("?lib:/books/3::title#books/3"), "{mirror}");
    // a descriptor has no name to stand beside: no sidecar is written
    // for it unless its own switch names one
    assert!(!d.join("prov.csv.meta.json").exists());
    let out = std::process::Command::new("sh")
        .env("QUARB_LOCALE", "C")
        .env("QUA", env!("CARGO_BIN_EXE_qua"))
        .env("QUERY", RECORDS)
        .current_dir(&d)
        .args([
            "-c",
            "\"$QUA\" --reproducible --csv --prov-fd=3 --prov-meta=/dev/fd/4 \"$QUERY\" \
             lib=lib.db > data.csv 3> prov.csv 4> run.meta",
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let meta = std::fs::read_to_string(d.join("run.meta")).unwrap();
    assert!(
        meta.starts_with("{\"mounts\": {\"lib\": \"lib.db\"}, \"query\": "),
        "{meta}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The sidecar (ruling AS131): beside a mirror with a name the tool
/// writes `FILE.meta.json`, a small JSON document of what the layer
/// stands on. An entry names its source by the mount's name, and
/// `mounts` says what each name stood for in the run.
#[test]
fn a_named_mirror_has_its_sidecar() {
    let d = fixture("sidecar");
    answer(&d, &["--csv", "--prov=prov.csv", RECORDS, "lib=lib.db"]);
    let meta = std::fs::read_to_string(d.join("prov.csv.meta.json")).unwrap();
    assert!(
        meta.starts_with(&format!(
            "{{\"mounts\": {{\"lib\": \"lib.db\"}}, \"query\": \"{RECORDS}\", \"engine\": \""
        )),
        "{meta}"
    );
    // (the fixture's runs hold their instants back: no `instant`);
    // after the settings, the file digest of each source that is a
    // file
    assert!(
        meta.ends_with(&format!(
            "\", \"origins\": 8, \"reproducible\": true, {}}}\n",
            file_digests(&d, "prov.csv")
        )),
        "{meta}"
    );
    // the bound, a seed and the run's instant where they are set
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(&d)
        .args([
            "--origins",
            "all",
            "--seed",
            "7",
            "--now",
            "2026-12-07T03:12:03Z",
            "--prov=prov.jsonl",
            "--jsonl",
            RECORDS,
            "lib=lib.db",
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let meta = std::fs::read_to_string(d.join("prov.jsonl.meta.json")).unwrap();
    assert!(
        meta.ends_with(&format!(
            "\", \"instant\": \"2026-12-07T03:12:03Z\", \"origins\": \"all\", \
             \"reproducible\": false, \"seed\": 7, {}}}\n",
            file_digests(&d, "prov.jsonl")
        )),
        "{meta}"
    );
    // named elsewhere by its own switch
    answer(
        &d,
        &[
            "--csv",
            "--prov=other.csv",
            "--prov-meta=run.json",
            RECORDS,
            "lib=lib.db",
        ],
    );
    assert!(d.join("run.json").is_file());
    assert!(!d.join("other.csv.meta.json").exists());
    // and the switch asks for a layer written to a file
    let (_, err, ok) = qua(
        &d,
        &["--prov", "--prov-meta=run2.json", RECORDS, "lib=lib.db"],
    );
    assert!(!ok);
    assert!(err.contains("--prov=FILE"), "{err}");
    let _ = std::fs::remove_dir_all(&d);
}

/// A descriptor is checked and taken as the command line is read,
/// before the tool opens a file of its own: one that is not open is
/// an error that names the switch (the number would otherwise be the
/// tool's own next file, the source it had just opened), and so is
/// one open for reading, and the run's own three. A descriptor is
/// written through as it is, so what the caller wrote to it first
/// stays. One with no file named for the table of mounts says so in
/// one info line.
#[cfg(unix)]
#[test]
fn a_descriptor_is_the_callers_own() {
    let d = fixture("closed");
    let sh = |script: &str| {
        let out = std::process::Command::new("sh")
            .env("QUARB_LOCALE", "C")
            .env("QUA", env!("CARGO_BIN_EXE_qua"))
            .env("QUERY", RECORDS)
            .current_dir(&d)
            .args(["-c", script])
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stderr).trim().to_string(),
        )
    };
    let source = std::fs::read(d.join("lib.db")).unwrap();
    // not open: by its number and by its path
    for switch in ["--prov-fd=3", "--prov=/dev/fd/3"] {
        let (ok, err) = sh(&format!(
            "\"$QUA\" --reproducible --csv {switch} \"$QUERY\" lib=lib.db 3>&-"
        ));
        assert!(!ok, "{switch}");
        assert!(
            err.contains(&format!("{switch}: descriptor 3 is not open")),
            "{switch}: {err}"
        );
    }
    // open for reading: refused, and the file it reads is as it was
    let (ok, err) = sh("\"$QUA\" --reproducible --csv --prov-fd=3 \"$QUERY\" lib=lib.db 3< lib.db");
    assert!(!ok);
    assert!(err.contains("descriptor 3 is open for reading"), "{err}");
    assert_eq!(std::fs::read(d.join("lib.db")).unwrap(), source);
    // the run's own three
    let (ok, err) = sh("\"$QUA\" --reproducible --csv --prov-fd=1 \"$QUERY\" lib=lib.db");
    assert!(!ok);
    assert!(err.contains("--prov-fd=1: descriptors 0, 1 and 2"), "{err}");
    // (by their names too: opened as a file, the answer's own stream
    // would be emptied under the answer where it is a file)
    let (ok, err) =
        sh("\"$QUA\" --reproducible --csv --prov=/dev/stdout \"$QUERY\" lib=lib.db > answer.csv");
    assert!(!ok);
    assert!(
        err.contains("--prov=/dev/stdout: descriptors 0, 1 and 2"),
        "{err}"
    );
    // an append: what the file held stays
    std::fs::write(d.join("kept.csv"), "kept line\n").unwrap();
    let (ok, err) = sh(
        "\"$QUA\" --reproducible --csv --prov-fd=3 \"$QUERY\" lib=lib.db > data.csv \
         3>> kept.csv",
    );
    assert!(ok, "{err}");
    assert!(
        std::fs::read_to_string(d.join("kept.csv"))
            .unwrap()
            .starts_with("kept line\nt,y,n\n"),
        "an appended mirror"
    );
    // written through as it is: a line the caller wrote first stays
    let (ok, err) = sh(
        "{ printf '# mine\\n' >&3; \"$QUA\" --reproducible --csv --prov-fd=3 \"$QUERY\" \
         lib=lib.db > data.csv; } 3> prov.csv",
    );
    assert!(ok, "{err}");
    let mirror = std::fs::read_to_string(d.join("prov.csv")).unwrap();
    assert!(mirror.starts_with("# mine\nt,y,n\n"), "{mirror}");
    // no file named for the table of mounts: one info line
    let (ok, err) = sh(
        "\"$QUA\" --reproducible --diagnostics=info --csv --prov-fd=3 \"$QUERY\" lib=lib.db \
         > data.csv 3> prov.csv",
    );
    assert!(ok, "{err}");
    assert!(
        err.contains("info MOUNTS_NOT_WRITTEN (--prov-fd): the provenance went to a descriptor"),
        "{err}"
    );
    assert!(err.contains("qua man MOUNTS_NOT_WRITTEN"), "{err}");
    // the path of a descriptor is the same thing
    let (ok, err) = sh(
        "\"$QUA\" --reproducible --csv --prov=/dev/fd/3 \"$QUERY\" lib=lib.db \
         > data2.csv 3> prov2.csv",
    );
    assert!(ok, "{err}");
    assert_eq!(
        std::fs::read_to_string(d.join("prov2.csv")).unwrap(),
        std::fs::read_to_string(d.join("prov.csv")).unwrap()
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The bare switch has no form beside the outputs that are no
/// document of their own, and its refusal names the file form.
/// (Beside `--save` the layer is saved beside the answer since 0.78:
/// `provenance_save.rs`.)
#[test]
fn what_the_switch_refuses() {
    let d = fixture("refused");
    for form in ["--csv", "--jsonl", "--pretty"] {
        let (_, err, ok) = qua(&d, &["--prov", form, RECORDS, "lib=lib.db"]);
        assert!(!ok, "{form}");
        assert!(err.contains("--prov=FILE"), "{form}: {err}");
    }
    // a file that cannot be written is said, with its name
    let (_, err, ok) = qua(
        &d,
        &[
            "--prov=no-such-directory/prov.csv",
            "--csv",
            RECORDS,
            "lib=lib.db",
        ],
    );
    assert!(!ok);
    assert!(
        err.contains("--prov=no-such-directory/prov.csv: writing the provenance"),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&d);
}
