//! Names in a pushed answer and in an Oracle schema, live.
//!
//! A record of a pushed answer is named as the query names its
//! fields, whatever label the database gives a column: PostgreSQL
//! returns a bare alias in lower case and Oracle in capitals, and the
//! record was named by the label (`%(Title = ::title)` answered
//! `title` by the plan on PostgreSQL in 0.79.0, `Title` by the scan).
//!
//! An Oracle schema lists a name stored with no lowercase letter in
//! lower case (spec: Names Across Domains; the user's rulings of
//! 2026-12-19, L45 and L46), a statement names what is stored, and a
//! plan writes a name bare where the server finds it so.
//!
//! The tests need the test servers: `scripts/test-dbs.sh up` starts
//! them in local containers, and `QUARB_PG` and `QUARB_ORACLE_CAPS`
//! name the music fixture on each
//! (`~/.local/share/quarb/test-dbs/env.sh`). The table `notes` of
//! the last test is made by hand in a schema of its own, `QT_NOTES`
//! (the deployment's runbook has the commands). Without its variable
//! a test passes with nothing asked.

/// Standard output and what `--diagnostics=info` said, the target
/// left out of both, with the switches given.
fn qua(target: &str, switches: &[&str], query: &str) -> (String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .arg("--diagnostics=info")
        .args(switches)
        .args([query, target])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let clean = |bytes: &[u8]| {
        String::from_utf8_lossy(bytes)
            .replace(target, "<target>")
            .trim()
            .to_string()
    };
    (clean(&out.stdout), clean(&out.stderr))
}

/// The answer by the plan and by the scan, with what the plan's run
/// said.
fn both(target: &str, query: &str) -> (String, String, String) {
    let (pushed, said) = qua(target, &[], query);
    let (scanned, _) = qua(target, &["--no-pushdown"], query);
    (pushed, scanned, said)
}

#[test]
fn a_pushed_record_is_named_as_the_query_names_it_on_postgresql() {
    let Ok(pg) = std::env::var("QUARB_PG") else {
        return;
    };
    let (pushed, scanned, said) = both(
        &pg,
        "/albums/*[::year > 1930] | %(Title = ::title; Y = ::year)",
    );
    assert_eq!(pushed, "%(Title = \"Mikrokosmos\"; Y = 1939)", "{said}");
    assert_eq!(pushed, scanned);
    assert!(
        said.contains("info PUSHED (query): pushdown: SELECT"),
        "{said}"
    );
}

#[test]
fn an_ordinary_oracle_schema_answers_as_the_others_do() {
    let Ok(oracle) = std::env::var("QUARB_ORACLE_CAPS") else {
        return;
    };
    for (query, answer) in [
        ("/* | :name", "albums\nartists\ninvoices\nsessions\ntracks"),
        (
            "/tracks/1 | %",
            "%(id = 1; title = \"Mars\"; secs = 430; price = 1.29; album_id = 1)",
        ),
        ("/tracks/1::album_id-->::title", "The Planets"),
        // the stored capitals are no name of the arbor
        ("/TRACKS/*::title @| count", "0"),
    ] {
        let (out, said) = qua(&oracle, &[], query);
        assert_eq!(out, answer, "{query}: {said}");
    }
    // a plan writes the listed names bare, and its record is the
    // scan's, field for field
    for query in [
        "/tracks/*[::price < 1] | %(::title; ::price)",
        "/albums/*[::year > 1930] | %(Title = ::title; Y = ::year)",
        "/albums/*[::year > 1930] | %",
        "/tracks/*::price @| sum",
    ] {
        let (pushed, scanned, said) = both(&oracle, query);
        assert_eq!(pushed, scanned, "{query}");
        assert!(
            said.contains("info PUSHED (query): pushdown: SELECT"),
            "{query}: {said}"
        );
    }
    let (pushed, _, said) = both(&oracle, "/tracks/*[::price < 1] | %(::title; ::price)");
    assert!(
        pushed.starts_with("%(title = \"Venus\"; price = 0.99)"),
        "{pushed}"
    );
    assert!(
        said.contains(
            "pushdown: SELECT tracks.title, tracks.price FROM tracks WHERE tracks.price < 1"
        ),
        "{said}"
    );
}

/// A name that only quotes could have written is listed in lower
/// case with the rest, read by the statements as it is stored, and
/// kept off a plan, told by its own reason.
#[test]
fn a_name_oracle_takes_only_in_quotes_is_listed_and_read() {
    let Ok(oracle) = std::env::var("QUARB_ORACLE_CAPS") else {
        return;
    };
    let notes = oracle.replace("qt_music_caps", "qt_notes");
    let (out, said) = qua(&notes, &[], "/notes/1 | :props");
    assert_eq!(
        out, "@(::id; ::title; ::comment; ::level; ::'read on'; ::order)",
        "{said}"
    );
    let (out, _) = qua(&notes, &[], "/notes/1::comment");
    assert_eq!(out, "the catalogue of ships");
    let (out, said) = qua(&notes, &[], "/notes/*[::level > 1]::title");
    assert_eq!(out, "The Iliad\nHamlet");
    assert!(
        said.contains(
            "info NAME_NOT_PUSHED (query): column name \"level\" would be written bare, and \
             Oracle takes LEVEL as a name only in quotes; scanning"
        ),
        "{said}"
    );
    // a name the server folded is pushed there as anywhere
    let (out, said) = qua(&notes, &[], "/notes/*[::id > 1]::title");
    assert_eq!(out, "Emma\nHamlet");
    assert!(
        said.contains("pushdown: SELECT notes.title FROM notes"),
        "{said}"
    );
}
