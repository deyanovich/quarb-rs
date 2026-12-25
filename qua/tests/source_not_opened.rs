//! A source that cannot be opened or read is told under a code of
//! its own (the user's ruling of 2026-12-22, L110: "agreed, (a)";
//! the engine's item WI115): `error SOURCE_NOT_OPENED (mount): …`,
//! the message naming the mount and its target and giving the
//! reader's own words. No query runs. Through 0.79 the tool printed
//! the older form, `Error:` and a chain of causes, with no code
//! (lang's use case of 2026-12-22: a wrong path in a model of five
//! mounts).
//!
//! The code is what the OPENING shows: a file that is not there, one
//! that cannot be read, one that is not what its name or its reading
//! says, a target pointed at the reading that reads it, a `root=`
//! that names nothing in the source; and the document on standard
//! input that does not parse. What the MOUNT STRING ALONE shows
//! wrong is a fault of the mount string, as a word that is no
//! reading is, `error SYNTAX (mount): …`, the words kept: an option
//! that is not known, a value that an option does not take, an
//! option that the target's kind does not take, a scheme that no
//! source opens (the documents' session's ruling of 2026-12-23 on
//! the code's row).
//!
//! Every text held here is what the tool printed when this was
//! built.

use std::path::{Path, PathBuf};

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-notopened-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("sp.json"),
        r#"{"people": [{"name": "Homer", "id": 1}, {"name": "Hesiod", "id": 2}]}"#,
    )
    .unwrap();
    dir
}

/// Standard output without its last line end, standard error
/// trimmed, and whether the run succeeded.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .env_remove("QUARB_TRACK")
        .env_remove("QUARB_OFFLINE")
        .current_dir(dir)
        .args(args)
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

/// A run with a document on its standard input.
fn qua_over(dir: &Path, args: &[&str], document: &str) -> (String, String, bool) {
    use std::io::Write as _;
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .env_remove("QUARB_TRACK")
        .env_remove("QUARB_OFFLINE")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(document.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

/// What a refused run says: nothing is printed, and the status is
/// a failure's.
fn refused(dir: &Path, args: &[&str]) -> String {
    let (out, err, good) = qua(dir, args);
    assert!(!good, "{args:?}: {out}");
    assert_eq!(out, "", "{args:?}: no query runs");
    err
}

/// The line of a source that was not opened: the code at the mount,
/// the mount as it is written, the reader's own words, and the door
/// to the code's page.
fn not_opened(mount: &str, said: &str) -> String {
    format!(
        "error SOURCE_NOT_OPENED (mount): mount '{mount}': {said}. Check the source: qua man \
         SOURCE_NOT_OPENED"
    )
}

/// The system's words for a file that is not there.
const ABSENT: &str = "No such file or directory (os error 2)";

/// The workbook library's words for one.
const NO_WORKBOOK: &str = "xlsx: Xlsx error: I/O error: No such file or directory (os error 2)";

/// A file that is not there, by itself: the mount is named as it is
/// written, and after it stand the reader's own words, the
/// library's line with them. Each reader says it its own way; the
/// code and the naming of the mount are the same for all.
#[test]
fn a_file_that_is_not_there() {
    let d = scratch("absent");
    // (it printed "Error: opening workbook nosuch.xlsx", a blank
    // line, "Caused by:" and the library's line)
    assert_eq!(
        refused(&d, &["/*", "nosuch.xlsx"]),
        not_opened(
            "nosuch.xlsx",
            &format!("opening workbook nosuch.xlsx: {NO_WORKBOOK}")
        )
    );
    // (it printed "Error: reading nosuch.json", a blank line,
    // "Caused by:" and "No such file or directory (os error 2)")
    assert_eq!(
        refused(&d, &["/*", "nosuch.json"]),
        not_opened("nosuch.json", &format!("reading nosuch.json: {ABSENT}"))
    );
    assert_eq!(
        refused(&d, &["/row", "nosuch.csv"]),
        not_opened("nosuch.csv", &format!("reading nosuch.csv: {ABSENT}"))
    );
    // a database's file, which the tool opens by a door of its own
    // (the three lines under "Caused by:" were the database
    // library's, each holding the next)
    assert_eq!(
        refused(&d, &["/*", "nosuch.db"]),
        not_opened(
            "nosuch.db",
            "opening SQLite database: sqlite: unable to open database file: nosuch.db: Error code 14: unable to open database file"
        )
    );
    // under a reading, and under an option
    assert_eq!(
        refused(&d, &["/*", "text:nosuch.txt"]),
        not_opened("text:nosuch.txt", &format!("reading nosuch.txt: {ABSENT}"))
    );
    assert_eq!(
        refused(&d, &["/*", "nosuch.json?format=json"]),
        not_opened(
            "nosuch.json?format=json",
            &format!("reading nosuch.json: {ABSENT}")
        )
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Under a name on the command line the message names the mount by
/// its name with its target, alone or beside another source; the
/// source that opens does not run the query either.
#[test]
fn a_named_mount_that_is_not_there() {
    let d = scratch("named");
    let line = not_opened(
        "lib=nosuch.xlsx",
        &format!("opening workbook nosuch.xlsx: {NO_WORKBOOK}"),
    );
    assert_eq!(refused(&d, &["/lib/*", "lib=nosuch.xlsx"]), line);
    assert_eq!(
        refused(&d, &["/sp/people/*", "sp.json", "lib=nosuch.xlsx"]),
        line
    );
    assert_eq!(
        refused(&d, &["/sp/people/*", "lib=nosuch.xlsx", "sp.json"]),
        line
    );
    // with no name, beside another: the target as it is written
    assert_eq!(
        refused(&d, &["/sp/people/*", "sp.json", "nosuch.xlsx"]),
        not_opened(
            "nosuch.xlsx",
            &format!("opening workbook nosuch.xlsx: {NO_WORKBOOK}")
        )
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Under a model's `mount lib=nosuch.xlsx;` (lang's probe
/// `miss.model`): the mount's name, and its target as the model
/// reads it, from the model file's own directory. On 0.79 it
/// answered "Error: opening workbook" and the library's "I/O
/// error", with neither the file nor the mount.
#[test]
fn a_models_mount_that_is_not_there() {
    let d = scratch("model");
    std::fs::write(d.join("miss.model"), "mount lib=nosuch.xlsx;\n").unwrap();
    assert_eq!(
        refused(&d, &["--model", "miss.model", "/lib/*"]),
        not_opened(
            "lib=nosuch.xlsx",
            &format!("opening workbook nosuch.xlsx: {NO_WORKBOOK}")
        )
    );
    // one wrong path among several mounts
    std::fs::write(
        d.join("several.model"),
        "mount a=sp.json;\nmount b=nosuch.csv;\nmount c=sp.json;\n",
    )
    .unwrap();
    assert_eq!(
        refused(&d, &["--model", "several.model", "/a/people/*"]),
        not_opened("b=nosuch.csv", &format!("reading nosuch.csv: {ABSENT}"))
    );
    // a model in a directory of its own reads its targets from there
    std::fs::create_dir_all(d.join("sub")).unwrap();
    std::fs::write(d.join("sub/in.model"), "mount lib=nosuch.xlsx;\n").unwrap();
    assert_eq!(
        refused(&d, &["--model", "sub/in.model", "/lib/*"]),
        not_opened(
            "lib=sub/nosuch.xlsx",
            &format!("opening workbook sub/nosuch.xlsx: {NO_WORKBOOK}")
        )
    );
    // a model's apex mount
    std::fs::write(d.join("apex.model"), "mount nosuch.xlsx;\n").unwrap();
    assert_eq!(
        refused(&d, &["--model", "apex.model", "/*"]),
        not_opened(
            "nosuch.xlsx",
            &format!("opening workbook nosuch.xlsx: {NO_WORKBOOK}")
        )
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A file that is there and is not what its name says: no workbook
/// under a workbook's name, no JSON under a JSON name, no database
/// under a database's.
#[test]
fn a_file_that_is_not_what_its_name_says() {
    let d = scratch("misnamed");
    std::fs::write(d.join("fake.xlsx"), "this is no workbook\n").unwrap();
    let no_zip = "opening workbook fake.xlsx: xlsx: Xlsx error: Zip error: invalid Zip archive: \
                  Could not find EOCD";
    assert_eq!(
        refused(&d, &["/*", "fake.xlsx"]),
        not_opened("fake.xlsx", no_zip)
    );
    assert_eq!(
        refused(&d, &["/lib/*", "lib=fake.xlsx"]),
        not_opened("lib=fake.xlsx", no_zip)
    );
    std::fs::write(d.join("bad.json"), "{\"a\": \n").unwrap();
    assert_eq!(
        refused(&d, &["/*", "bad.json"]),
        not_opened(
            "bad.json",
            "parsing JSON: EOF while parsing a value at line 2 column 0"
        )
    );
    std::fs::write(d.join("fake.db"), "this is no database\n").unwrap();
    assert_eq!(
        refused(&d, &["/*", "fake.db"]),
        not_opened(
            "fake.db",
            "opening SQLite database: sqlite: file is not a database: Error code 26: file is not a database"
        )
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A database read under a CSV name (through 0.79 `--save out.csv`
/// wrote one): it printed "Error: parsing CSV" and, under "Caused
/// by:", "not valid UTF-8 at byte 98 (no byte-order mark, no
/// declaration); say its encoding with ?encoding=LABEL".
#[test]
fn a_database_under_a_csv_name() {
    let d = scratch("dbcsv");
    {
        let db = rusqlite::Connection::open(d.join("base.csv")).unwrap();
        db.execute_batch(
            "create table result (name text, id integer);
             insert into result values ('Homer', 1);",
        )
        .unwrap();
    }
    // (the byte's place is the database library's own)
    for (args, mount) in [
        (&["/result/* @| count", "base.csv"][..], "base.csv"),
        (&["/r/result/* @| count", "r=base.csv"][..], "r=base.csv"),
    ] {
        let said = refused(&d, args);
        assert!(
            said.starts_with(&format!(
                "error SOURCE_NOT_OPENED (mount): mount '{mount}': parsing CSV: not valid UTF-8 \
                 at byte "
            )),
            "{said}"
        );
        assert!(
            said.ends_with(
                " (no byte-order mark, no declaration); say its encoding with ?encoding=LABEL. \
                 Check the source: qua man SOURCE_NOT_OPENED"
            ),
            "{said}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// An option that a mount string does not have: `error SYNTAX
/// (mount): …`, as a word that is no reading is told, the words as
/// they were. It printed "Error: unknown option 'header=' on
/// titled.xlsx — a file or directory takes encoding=, …". No file
/// is asked for: the option is refused where the mount string is
/// read, and the workbook named here is not there.
#[test]
fn an_option_that_a_mount_string_does_not_have() {
    let d = scratch("option");
    // a file or a directory, alone, under a name, under a model
    let file = "error SYNTAX (mount): parse error: unknown option 'header=' on titled.xlsx — \
                a file or directory takes encoding=, format=, graft=, crosslinks=, schema=, \
                delimiter=, decimal=, null=, headerrow=, and a directory graft and include=";
    assert_eq!(refused(&d, &["/*", "titled.xlsx?header=2"]), file);
    assert_eq!(refused(&d, &["/t/*", "t=titled.xlsx?header=2"]), file);
    std::fs::write(d.join("opt.model"), "mount t=titled.xlsx?header=2;\n").unwrap();
    assert_eq!(refused(&d, &["--model", "opt.model", "/t/*"]), file);
    // a reading
    assert_eq!(
        refused(&d, &["/*", "text:sp.json?header=2"]),
        "error SYNTAX (mount): parse error: unknown option 'header=' on sp.json — this reader \
         takes encoding=, references=, notes=, scheme=, milestones=, format=, and over a \
         directory include="
    );
    // a reader that takes `encoding=` alone
    assert_eq!(
        refused(&d, &["/*", "git:.?header=2"]),
        "error SYNTAX (mount): parse error: unknown option 'header=' on git:.: it takes \
         encoding= alone"
    );
    // a word that is no reading, as before
    assert_eq!(
        refused(&d, &["/*", "xyz:sp.json"]),
        "error SYNTAX (mount): parse error: the mount string 'xyz:sp.json': 'xyz:' is no \
         reading and no source this build opens (the readings: text, corpus, lit, koine, \
         lines, code, web, json2, yaml2, toml2, cbor2); a file whose name opens so is written \
         with './' in front, './xyz:sp.json'"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A store's own refusal of an option that its target does not take
/// is the same fault, told the same way. The store words it in an
/// error of its own, before anything is connected: none of these
/// targets is opened. They printed "Error: connecting to BigQuery"
/// and the store's words under "Caused by:".
#[test]
fn an_option_that_a_stores_target_does_not_take() {
    let d = scratch("store");
    let bigquery = "connecting to BigQuery: bigquery target: unknown option 'access_token=': \
                    the target takes account= (expected \
                    bigquery://PROJECT/DATASET[?account=EMAIL])";
    assert_eq!(
        refused(&d, &["/b/*", "b=bigquery://?access_token=SECRETTOK"]),
        format!(
            "error SYNTAX (mount): parse error: mount 'b=bigquery://?access_token=***': \
             {bigquery}"
        )
    );
    // alone, by the door the tool opens a database through
    assert_eq!(
        refused(&d, &["/*", "bigquery://?access_token=SECRETTOK"]),
        format!(
            "error SYNTAX (mount): parse error: mount 'bigquery://?access_token=***': {bigquery}"
        )
    );
    assert_eq!(
        refused(&d, &["/r/*", "r=redis://127.0.0.1:1/0?scam=1"]),
        "error SYNTAX (mount): parse error: mount 'r=redis://127.0.0.1:1/0?scam=***': \
         connecting to Redis: redis target: unknown option 'scam=': the target takes scan= \
         (expected redis://[USER:PASS@]HOST[:PORT][/DB])"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A file that the run names beside its sources and cannot open or
/// read is told under the same code at a site of its own, named for
/// what names the file (the user's ruling of 2026-12-23 on L114,
/// "(a)", for a model and a definitions file; the others by lang's
/// reading of it): `model`, `defs`, `units`, `desm`, `refs`. Each
/// printed with no code, as `Error: reading FILE` and the cause
/// under it, and a references document that was not there was passed
/// over in silence where a statement answered the query whole.
#[test]
fn a_file_that_the_run_names_and_cannot_open() {
    let d = scratch("files");
    std::fs::write(d.join("uses.model"), "use lib.model;\n").unwrap();
    std::fs::write(d.join("units.model"), "units nosuch.units;\n").unwrap();
    let db = rusqlite::Connection::open(d.join("works.db")).unwrap();
    db.execute_batch("CREATE TABLE works (id INTEGER PRIMARY KEY, title TEXT);")
        .unwrap();
    drop(db);
    let line = |site: &str, said: &str| {
        format!(
            "error SOURCE_NOT_OPENED ({site}): {said}: {ABSENT}. Check the source: qua man \
             SOURCE_NOT_OPENED"
        )
    };
    for (args, site, said) in [
        (
            &["--model", "nosuch.model", "/*", "sp.json"][..],
            "model",
            "model 'nosuch.model'",
        ),
        (
            &["--model", "uses.model", "/*", "sp.json"],
            "model",
            "model 'lib.model' of a 'use' statement: reading lib.model",
        ),
        (
            &["--model", "units.model", "/*", "sp.json"],
            "units",
            "units file 'nosuch.units': reading nosuch.units",
        ),
        (
            &["--defs", "nosuch.quarb", "= 1"],
            "defs",
            "definitions 'nosuch.quarb'",
        ),
        (
            &["--desm", "nosuch.desm", "/*", "sp.json"],
            "desm",
            "sentence bond file 'nosuch.desm'",
        ),
        // a statement answers this one whole, and reads no such
        // document: the file is told all the same
        (
            &["--refs", "nosuch.json", "/works/* @| count", "works.db"],
            "refs",
            "references document 'nosuch.json'",
        ),
        (
            &["--refs", "nosuch.json", "/works/*[1]::title", "works.db"],
            "refs",
            "references document 'nosuch.json'",
        ),
    ] {
        assert_eq!(refused(&d, args), line(site, said), "{args:?}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// A value that an option does not take is the mount string's own
/// fault, told at the mount under SYNTAX, the words as they were.
/// They printed with no code, "Error: sp.json?encoding=nosuch:
/// unknown encoding label \"nosuch\"".
#[test]
fn a_value_that_an_option_does_not_take() {
    let d = scratch("value");
    std::fs::write(d.join("sp.csv"), "name,id\nHomer,1\n").unwrap();
    let encoding = "error SYNTAX (mount): parse error: sp.json?encoding=nosuch: unknown encoding \
                    label \"nosuch\"";
    assert_eq!(refused(&d, &["/*", "sp.json?encoding=nosuch"]), encoding);
    // under a name, beside another source
    assert_eq!(
        refused(&d, &["/a/*", "a=sp.json?encoding=nosuch", "b=sp.json"]),
        encoding
    );
    // under a reading the words are the reading's
    assert_eq!(
        refused(&d, &["/*", "text:sp.json?encoding=nosuch"]),
        "error SYNTAX (mount): parse error: unknown encoding label \"nosuch\""
    );
    let said = refused(&d, &["/*", "sp.json?format=nosuch"]);
    assert!(
        said.starts_with(
            "error SYNTAX (mount): parse error: sp.json?format=nosuch: format=\"nosuch\" names \
             no notation (one of json, "
        ),
        "{said}"
    );
    assert_eq!(
        refused(&d, &["/*", "text:sp.json?references=apa"]),
        "error SYNTAX (mount): parse error: references=apa — references= takes gost, gb7714, \
         din1505, iso690, cmos, ams"
    );
    assert_eq!(
        refused(&d, &["/row", "sp.csv?headerrow=0"]),
        "error SYNTAX (mount): parse error: sp.csv: headerrow= takes the number of the row that \
         holds the header, counted from one, as in ?headerrow=3"
    );
    assert_eq!(
        refused(&d, &["/row", "sp.csv?delimiter=nosuch"]),
        "error SYNTAX (mount): parse error: unknown delimiter \"nosuch\" (a character, or \
         comma, semicolon, tab, pipe)"
    );
    // a spelling table that the build has none of: the tables are a
    // list, so the name alone shows it (it was told as a source that
    // could not be opened, lang's finding of 2026-12-23 in the recipe
    // on old spelling)
    std::fs::write(d.join("g.txt"), "In the beginning.\n").unwrap();
    assert_eq!(
        refused(&d, &["//token @| count", "corpus:g.txt?modernize=klingon"]),
        "error SYNTAX (mount): parse error: corpus: modernize: unknown spelling table 'klingon' \
         (ru-1918, long-s)"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// An option that the target's kind does not take is the mount
/// string's fault too: `include=` on a file, `graft=` on one
/// document, `schema=` on a SQLite file, `headerrow=` on a JSON file
/// and on a database, by the tool's own door for a database's file
/// as under a name.
#[test]
fn an_option_that_the_targets_kind_does_not_take() {
    let d = scratch("kind");
    {
        let db = rusqlite::Connection::open(d.join("fk.db")).unwrap();
        db.execute_batch(
            "create table book (id integer primary key, title text);
             insert into book values (1, 'Iliad');",
        )
        .unwrap();
    }
    assert_eq!(
        refused(&d, &["/*", "sp.json?include=*.json"]),
        "error SYNTAX (mount): parse error: sp.json?include=*.json: include= names the files a \
         directory mount lists, as in text:DIR?include=*.txt; this target is a single file, an \
         archive, or a directory read as one document (treebank files), and the option \
         chooses nothing there"
    );
    assert_eq!(
        refused(&d, &["/*", "sp.json?graft=json2"]),
        "error SYNTAX (mount): parse error: sp.json: graft asks for the documents a mount holds \
         to be grafted, and graft=READING selects their reading (the leaves of a directory or \
         an archive, the cells of a database); this source is one document and grafts none — \
         read it under the property reading with its prefix, json2:FILE (yaml2:, toml2:)"
    );
    assert_eq!(
        refused(&d, &["/book/*", "fk.db?schema=main"]),
        "error SYNTAX (mount): parse error: fk.db: schema= names the schema a database is read \
         in (a DuckDB file's, and in the URL of PostgreSQL and SQL Server); this source has none"
    );
    let no_header = |file: &str| {
        format!(
            "error SYNTAX (mount): parse error: {file}: headerrow= names the row that holds the \
             header of a tabular source (a delimited file's line, a row of every sheet of a \
             workbook); this source has none"
        )
    };
    assert_eq!(
        refused(&d, &["/*", "sp.json?headerrow=2"]),
        no_header("sp.json")
    );
    // a database's file by the tool's own door, where the option was
    // passed over and the query answered; and under a name
    assert_eq!(
        refused(&d, &["/book/*::title", "fk.db?headerrow=2"]),
        no_header("fk.db")
    );
    assert_eq!(
        refused(&d, &["/erp/book/*::title", "erp=fk.db?headerrow=2"]),
        no_header("fk.db")
    );
    // without the option the door answers
    let (out, err, good) = qua(&d, &["/book/*::title", "fk.db"]);
    assert!(good && err.is_empty(), "{err}");
    assert_eq!(out, "Iliad");
    let _ = std::fs::remove_dir_all(&d);
}

/// A scheme that no source opens is the mount string's fault: no
/// address is asked for.
#[test]
fn a_scheme_that_no_source_opens() {
    let d = scratch("scheme");
    assert_eq!(
        refused(&d, &["/x", "nosuch://127.0.0.1:1/x.json"]),
        "error SYNTAX (mount): parse error: nosuch://127.0.0.1:1/x.json: a URL, and no source \
         of this build opens at 'nosuch://'; a file whose name opens so is written with './' \
         in front"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// What the opening shows keeps the code SOURCE_NOT_OPENED, and its
/// words name the target once: a file pointed at the reading that
/// reads it (it printed "mount 'notes.doc': notes.doc: a .doc file
/// reads through …", the target twice), and a `root=` that names
/// nothing in the source.
#[test]
fn what_the_opening_shows_names_the_target_once() {
    let d = scratch("once");
    std::fs::write(d.join("notes.doc"), "A note.\n").unwrap();
    assert_eq!(
        refused(&d, &["/*", "notes.doc"]),
        not_opened(
            "notes.doc",
            "a .doc file reads through the text model — text:notes.doc"
        )
    );
    assert_eq!(
        refused(&d, &["/lib/*", "lib=notes.doc"]),
        not_opened(
            "lib=notes.doc",
            "a .doc file reads through the text model — text:notes.doc"
        )
    );
    assert_eq!(
        refused(&d, &["/*", "sp.json?root=/nosuch"]),
        not_opened(
            "sp.json?root=/nosuch",
            "root: no node at \"/nosuch\" ('nosuch' names nothing under /)"
        )
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The line is one line, and says a thing once (lang's use of the
/// fourth working pin, 2026-12-23). A library's message of several
/// lines, the source line with a caret under it, broke the error
/// into six with the lead on a line of its own: a TOML text that
/// does not parse is told by its message and its place. And a
/// reader's error that prints its cause, over the cause itself, said
/// the cause twice or three times: a link of the chain that says
/// again what the link before it ended with is left out.
#[test]
fn the_line_is_one_line_and_says_a_thing_once() {
    let d = scratch("oneline");
    std::fs::write(
        d.join("twice.toml"),
        "[keeper]\n\"name\" = \"Aristarchus\"\n\"name\" = \"Zenodotus\"\n",
    )
    .unwrap();
    let line = refused(&d, &["/keeper::name", "twice.toml"]);
    assert_eq!(line.lines().count(), 1, "{line}");
    assert_eq!(
        line,
        not_opened(
            "twice.toml",
            "parsing TOML: duplicate key at line 3, column 1"
        )
    );
    std::fs::write(d.join("broken.xml"), "<shelf><scroll>Iliad</shelf>\n").unwrap();
    assert_eq!(
        refused(&d, &["/shelf/*", "broken.xml"]),
        not_opened(
            "broken.xml",
            "parsing XML: ill-formed document: expected `</scroll>`, but `</shelf>` was found"
        )
    );
    // (a database that is not there, and a file that is no database,
    // are held above without the repeats they had)
}

/// The document on standard input that does not parse is a source
/// that could not be read, told under the same code with the
/// reader's own words, and "standard input" before them where they
/// do not say it. It printed "Error: parsing standard input as JSON
/// (…)" and the parser's line under "Caused by:".
#[test]
fn a_document_on_standard_input_that_does_not_parse() {
    let d = scratch("stdin");
    let (out, err, good) = qua_over(&d, &["/a"], "{\"a\": \n");
    assert!(!good && out.is_empty(), "{out}");
    assert_eq!(
        err,
        "error SOURCE_NOT_OPENED (mount): parsing standard input as JSON (its default notation; \
         --format NAME or --yaml, --xml, --html, --text … name another): EOF while parsing a \
         value at line 2 column 0. Check the source: qua man SOURCE_NOT_OPENED"
    );
    let (out, err, good) = qua_over(&d, &["--yaml", "/a"], "a: 1\na: 2\n");
    assert!(!good && out.is_empty(), "{out}");
    assert_eq!(
        err,
        "error SOURCE_NOT_OPENED (mount): standard input: parsing YAML: the key 'a' is written \
         twice in the mapping at the root (it begins at line 1 column 1): a YAML mapping's keys \
         are unique. Check the source: qua man SOURCE_NOT_OPENED"
    );
    // a document that parses answers
    let (out, err, good) = qua_over(&d, &["/a::"], "{\"a\": 1}\n");
    assert!(good && err.is_empty(), "{err}");
    assert_eq!(out, "1");
    let _ = std::fs::remove_dir_all(&d);
}

/// A file whose path holds an equals sign reads as a named mount,
/// `year=1615/shelf.json` the mount `year` of `1615/shelf.json`,
/// which is not there. Where the whole string names what is there
/// the refusal says so and writes the spelling that reads it, with
/// `./` in front (lang's note of 2026-12-22; the backlog's WI72).
/// A mount whose target is missing and whose whole string names
/// nothing is told as before.
#[test]
fn a_path_that_holds_a_sign_is_pointed_at_its_dot_slash_form() {
    let d = scratch("sign");
    std::fs::create_dir_all(d.join("year=1615")).unwrap();
    std::fs::write(
        d.join("year=1615").join("shelf.json"),
        r#"{"books": [{"title": "Don Quixote"}]}"#,
    )
    .unwrap();
    assert_eq!(
        refused(&d, &["/books/1::title", "year=1615/shelf.json"]),
        "error SOURCE_NOT_OPENED (mount): mount 'year=1615/shelf.json': reading 1615/shelf.json: No \
         such file or directory (os error 2); 'year=1615/shelf.json' names a file or a directory \
         that is there, and a path that holds '=' is written with './' in front, \
         './year=1615/shelf.json'. Check the source: qua man SOURCE_NOT_OPENED"
    );
    let (out, err, good) = qua(&d, &["/books/1::title", "./year=1615/shelf.json"]);
    assert_eq!(
        (out.as_str(), err.as_str(), good),
        ("Don Quixote", "", true)
    );
    assert_eq!(
        refused(&d, &["/books/1::title", "year=1616/shelf.json"]),
        "error SOURCE_NOT_OPENED (mount): mount 'year=1616/shelf.json': reading 1616/shelf.json: No \
         such file or directory (os error 2). Check the source: qua man SOURCE_NOT_OPENED"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `lit:` over a directory that holds no document, an empty one or
/// one with a CSV file alone, says what the reading takes and that
/// the directory holds none. It was read as a file, and the refusal
/// was the system's, "reading nodoc: Is a directory (os error 21)"
/// (lang's note of 2026-12-22; the backlog's WI78).
#[test]
fn the_literary_reading_over_a_directory_with_no_document() {
    let d = scratch("litdir");
    std::fs::create_dir_all(d.join("nodoc")).unwrap();
    std::fs::create_dir_all(d.join("csvonly")).unwrap();
    std::fs::write(d.join("csvonly").join("t.csv"), "a,b\n1,2\n").unwrap();
    assert_eq!(
        refused(&d, &["//* @| count", "lit:nodoc"]),
        "error SOURCE_NOT_OPENED (mount): mount 'lit:nodoc': lit: reads TEI, USX, OSIS, USFM, \
         FictionBook, RNC, OpenCorpora, PROIEL and litogramma — the directory nodoc holds no \
         document. Check the source: qua man SOURCE_NOT_OPENED"
    );
    let csv = refused(&d, &["//* @| count", "lit:csvonly"]);
    assert!(
        csv.ends_with(
            "the directory csvonly holds no document. Check the source: qua man SOURCE_NOT_OPENED"
        ),
        "{csv}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `koine:` over a page with an element that the importer does not
/// take ends with the reading that takes the file, as the refusal of
/// a format with no importer does. It named the element alone
/// (lang's guide review of 2026-11-28, G1; the backlog's WI87).
#[test]
fn the_koine_route_points_at_the_native_reading() {
    let d = scratch("koine");
    std::fs::write(
        d.join("iliad.html"),
        "<html><body><h1>Iliad</h1><aside>note</aside><p>Sing, goddess.</p></body></html>",
    )
    .unwrap();
    assert_eq!(
        refused(&d, &["//* @| count", "koine:iliad.html"]),
        "error SOURCE_NOT_OPENED (mount): mount 'koine:iliad.html': importing iliad.html through \
         atrep: html import: unsupported element at block level: `<aside>` — the native reading is \
         text:iliad.html. Check the source: qua man SOURCE_NOT_OPENED"
    );
    let (out, err, good) = qua(&d, &["//* @| count", "text:iliad.html"]);
    assert_eq!((out.as_str(), err.as_str(), good), ("2", "", true));
    let _ = std::fs::remove_dir_all(&d);
}

/// A mount string that opens with a slash is a path whole, in a
/// model's statement as on a command line (spec: Mount Strings). A
/// name written with the slash of the path it is read at,
/// `/data=authors.csv`, asks for a file of that name, and where
/// there is none the line says which string mounts the source under
/// the name (lang's note of 2026-12-22; the backlog's WI71).
#[test]
fn a_name_written_with_a_slash_is_pointed_at_the_string_to_write() {
    let d = scratch("slash");
    std::fs::write(d.join("authors.csv"), "name,born\nHomer,-750\n").unwrap();
    std::fs::write(d.join("m.model"), "mount /data=authors.csv;\n").unwrap();
    assert_eq!(
        refused(&d, &["--model", "m.model", "/data/*[1]::name"]),
        "error SOURCE_NOT_OPENED (mount): mount '/data=authors.csv': reading /data=authors.csv: \
         No such file or directory (os error 2); a mount's name takes no slash, and a string \
         that opens with one is a path: 'data=authors.csv' mounts the source under the name \
         'data'. Check the source: qua man SOURCE_NOT_OPENED"
    );
    assert_eq!(
        refused(&d, &["/row[1]::name", "/data=authors.csv"]),
        "error SOURCE_NOT_OPENED (mount): mount '/data=authors.csv': reading /data=authors.csv: \
         No such file or directory (os error 2); a mount's name takes no slash, and a string \
         that opens with one is a path: 'data=authors.csv' mounts the source under the name \
         'data'. Check the source: qua man SOURCE_NOT_OPENED"
    );
    std::fs::write(d.join("ok.model"), "mount data=authors.csv;\n").unwrap();
    let (out, err, good) = qua(&d, &["--model", "ok.model", "/data/row[1]::name"]);
    assert_eq!((out.as_str(), err.as_str(), good), ("Homer", "", true));
    let _ = std::fs::remove_dir_all(&d);
}
