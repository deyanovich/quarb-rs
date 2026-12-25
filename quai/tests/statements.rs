//! A session over a database sends statements as a one-shot run
//! does, warns where the database and what it holds of it have
//! parted, and reads the database again on `remount`
//! (`SQL-OPTIMIZATION.md`, section 7, item 6; the user's ruling of
//! 2026-12-21 on IM104: "(a), and I would add that if an
//! inconsistency is detected, a warning should be issued suggesting
//! to remount the db as the catalog might be stale").
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quai-statements-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("works.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE authors (id INTEGER PRIMARY KEY, name TEXT, city TEXT);
         INSERT INTO authors VALUES (1, 'Homer', 'Chios'), (2, 'Hesiod', 'Ascra'),
           (3, 'Sappho', 'Lesbos'), (4, 'Pindar', 'Thebes');
         CREATE TABLE works (id INTEGER PRIMARY KEY,
           author_id INTEGER REFERENCES authors(id), title TEXT, kind TEXT, lines INTEGER);
         INSERT INTO works VALUES (1, 1, 'Iliad', 'epic', 15693),
           (2, 1, 'Odyssey', 'epic', 12109), (3, 2, 'Theogony', 'epic', 1022),
           (4, 2, 'Works and Days', 'didactic', 828), (5, 3, 'Ode to Aphrodite', 'lyric', 28),
           (6, 4, 'First Olympian', 'lyric', 116);",
    )
    .unwrap();
    dir
}

/// A notebook's transcript at the info level: a filter cell's
/// statement is the one-shot run's, and the session holds nothing of
/// the table after it, where it read the table whole.
#[test]
fn a_notebooks_filter_cell_sends_its_statement() {
    let dir = fixture("notebook");
    std::fs::write(
        dir.join("cells.quai"),
        "    /works/*[::kind = \"epic\"] @| count\n\n    /works:::n-loaded\n\n    \
         /works/*[::kind = \"epic\"]::title\n\n    /works:::n-loaded\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_quai"))
        .args(["--info", "--run", "cells.quai", "works.db"])
        .current_dir(&dir)
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        concat!(
            "&1  /works/*[::kind = \"epic\"] @| count\n",
            "    3\n",
            "    info PUSHED (query): pushdown: SELECT COUNT(*) FROM works WHERE works.kind = 'epic'\n",
            "\n",
            "&2  /works:::n-loaded\n",
            "    0\n",
            "    info WALK_NOT_PUSHED (query): navigation beyond /table/* (SQL sees tables and rows); scanning\n",
            "\n",
            "&3  /works/*[::kind = \"epic\"]::title\n",
            "    Iliad\n",
            "    Odyssey\n",
            "    Theogony\n",
            "    info PUSHED (query): pushdown: SELECT works.title FROM works WHERE works.kind = 'epic' ORDER BY works.id\n",
            "\n",
            "&4  /works:::n-loaded\n",
            "    0\n",
            "    info WALK_NOT_PUSHED (query): navigation beyond /table/* (SQL sees tables and rows); scanning\n",
            "\n",
        )
    );
}

/// What only a session holds stays the engine's: a line that reads a
/// value kept for the session (`$,n`) is no statement, since a
/// one-shot run of it would have no such value, and a line that
/// calls a fragment of the session is planned as the query the
/// fragment stands for.
#[test]
fn a_line_over_the_sessions_own_state_is_the_engines() {
    let dir = fixture("state");
    std::fs::write(
        dir.join("cells.quai"),
        "    /works/*[2]::lines | ,n\n\n    /works/*[::lines > $,n]::title\n\n    \
         def &epics: /works/*[::kind = \"epic\"];\n\n    &epics @| count\n\n    \
         /works:::n-loaded\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_quai"))
        .args(["--info", "--run", "cells.quai", "works.db"])
        .current_dir(&dir)
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        concat!(
            "&1  /works/*[2]::lines | ,n\n",
            "    info TAKE_NOT_PUSHED (query): an ordinal predicate on rows (SQL rows are unordered; ORDER BY + LIMIT); scanning\n",
            "\n",
            "&2  /works/*[::lines > $,n]::title\n",
            "    Iliad\n",
            "    info STATE_NOT_PUSHED (query): the 'session-read' operand (pushed values, topics and captures are Quarb-side state); scanning\n",
            "\n",
            "&3  def &epics: /works/*[::kind = \"epic\"];\n",
            "\n",
            "&4  &epics @| count\n",
            "    3\n",
            "    info PUSHED (query): pushdown: SELECT COUNT(*) FROM works WHERE works.kind = 'epic'\n",
            "\n",
            "&5  /works:::n-loaded\n",
            "    6\n",
            "    info WALK_NOT_PUSHED (query): navigation beyond /table/* (SQL sees tables and rows); scanning\n",
            "\n",
        )
    );
}

/// A session at a terminal's place: lines go in one at a time, and
/// what the session wrote for each is read before the next goes in,
/// so that the database can be changed between two lines.
struct Quai {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    out: std::sync::mpsc::Receiver<String>,
    err: std::sync::mpsc::Receiver<String>,
    n: usize,
}

impl Quai {
    fn over(dir: &Path, args: &[&str]) -> Quai {
        let mut child = Command::new(env!("CARGO_BIN_EXE_quai"))
            .args(args)
            .arg("works.db")
            .current_dir(dir)
            .env("NO_COLOR", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        // a channel a stream, each line as it is written. (One
        // channel held both, and the two readers raced: under a
        // loaded machine a marker on the one stream reached it
        // before the error on the other that was written first, and
        // the line read as having said nothing.)
        let (tx, out) = std::sync::mpsc::channel();
        let (tx2, err) = std::sync::mpsc::channel();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout)
                .lines()
                .map_while(Result::ok)
            {
                let _ = tx.send(line);
            }
        });
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stderr)
                .lines()
                .map_while(Result::ok)
            {
                let _ = tx2.send(line);
            }
        });
        Quai {
            child,
            stdin,
            out,
            err,
            n: 0,
        }
    }

    /// One line, and what the session wrote for it: what it printed,
    /// its answers and what it was told, then what it refused. Each
    /// stream is read up to a marker of its own sent after the line:
    /// an answer that holds the marker on the one, and on the other
    /// the refusal of a word that is no command, which names it.
    fn line(&mut self, line: &str) -> Vec<String> {
        self.n += 1;
        let marker = format!("marker-{}", self.n);
        let refused = format!("marker_refused_{}", self.n);
        writeln!(self.stdin, "{line}").unwrap();
        writeln!(self.stdin, "^ | \"{marker}\"").unwrap();
        writeln!(self.stdin, "= {refused}").unwrap();
        self.stdin.flush().unwrap();
        let mut said = Vec::new();
        for (stream, mark) in [(&self.out, &marker), (&self.err, &refused)] {
            loop {
                let got = stream
                    .recv_timeout(std::time::Duration::from_secs(120))
                    .unwrap_or_else(|_| panic!("no answer to {line:?}; so far: {said:?}"));
                if got.contains(mark.as_str()) {
                    break;
                }
                // (the session's greeting stands before the first answer)
                if !got.starts_with("quai \u{2014} ") {
                    said.push(got);
                }
            }
        }
        said
    }
}

impl Drop for Quai {
    fn drop(&mut self) {
        let _ = writeln!(self.stdin, ":quit");
        let _ = self.child.wait();
    }
}

/// The database moves under a session at the prompt: the rows it
/// holds stay as they were read, the line that meets one of them
/// changed warns and names `remount`, and `remount` reads the
/// database again.
#[test]
fn a_session_warns_of_a_changed_row_and_remount_reads_again() {
    let dir = fixture("prompt");
    let mut q = Quai::over(&dir, &[]);
    // (a line no statement answers whole: a reference in its record)
    let line = r#"/works/*[::kind = "epic"] | %(::id; ::lines; by = ::author_id-->::name)"#;
    assert_eq!(
        q.line(line),
        vec![
            "%(id = 1; lines = 15693; by = \"Homer\")",
            "%(id = 2; lines = 12109; by = \"Homer\")",
            "%(id = 3; lines = 1022; by = \"Hesiod\")"
        ]
    );
    rusqlite::Connection::open(dir.join("works.db"))
        .unwrap()
        .execute_batch(
            "UPDATE works SET lines = 15694 WHERE id = 1;
             INSERT INTO works VALUES (7, 2, 'Shield of Heracles', 'epic', 480);",
        )
        .unwrap();
    assert_eq!(
        q.line(line),
        vec![
            "%(id = 1; lines = 15693; by = \"Homer\")",
            "%(id = 2; lines = 12109; by = \"Homer\")",
            "%(id = 3; lines = 1022; by = \"Hesiod\")",
            "%(id = 7; lines = 480; by = \"Hesiod\")",
            "warning SOURCE_CHANGED (mount): a row of the table 'works' is in \
             the database with other values than this session holds (/works/1, \
             column 'lines'), and the session keeps what it first read; what \
             the session holds of the database may be stale, its catalog \
             included. Remount to read it again: man SOURCE_CHANGED"
        ]
    );
    assert_eq!(
        q.line("remount"),
        vec!["remounted: / (an apex mount: the one source is the root)"]
    );
    assert_eq!(
        q.line(line),
        vec![
            "%(id = 1; lines = 15694; by = \"Homer\")",
            "%(id = 2; lines = 12109; by = \"Homer\")",
            "%(id = 3; lines = 1022; by = \"Hesiod\")",
            "%(id = 7; lines = 480; by = \"Hesiod\")"
        ]
    );
}

/// A column renamed in the file under a session at the prompt, and a
/// table made: "the tables and the columns that a session knows of a
/// source are the ones it read at the mount, until remount, whatever
/// the kind of the source" (spec: The session's sources; the user's
/// ruling of 2026-12-23, L119). A line over the name the session
/// read is planned by it, and told that the database has changed
/// where the database refuses its statement; a line over the new
/// name, or the new table, finds it unknown, as over a server, and
/// is told of no change, the session having looked for none; a line
/// that reads rows of the table as it now is, is told; `remount`
/// reads the file again.
#[test]
fn a_name_made_since_the_mount_is_unknown_until_remount() {
    let dir = fixture("renamed");
    let mut q = Quai::over(&dir, &[]);
    let (old, new) = (
        r#"/works/*[::kind = "epic"] @| count"#,
        r#"/works/*[::genre = "epic"] @| count"#,
    );
    // the session holds the table whole
    assert_eq!(q.line("/works/* @| count | ,all"), Vec::<String>::new());
    assert_eq!(q.line(old), vec!["3"]);
    rusqlite::Connection::open(dir.join("works.db"))
        .unwrap()
        .execute_batch(
            "ALTER TABLE works RENAME COLUMN kind TO genre;
             CREATE TABLE places (id INTEGER PRIMARY KEY, name TEXT);
             INSERT INTO places VALUES (1, 'Chios');",
        )
        .unwrap();
    assert_eq!(
        q.line(old),
        vec![
            "3",
            "warning SOURCE_CHANGED (mount): the database's catalog is no \
             longer the one this session read at the mount: the table 'works' \
             has the columns id, author_id, title, genre, lines, where the \
             session holds id, author_id, title, kind, lines; what the \
             session holds of the database may be stale, its catalog \
             included. Remount to read it again: man SOURCE_CHANGED"
        ]
    );
    assert_eq!(
        q.line(new),
        vec![
            "0",
            "warning UNKNOWN_PROPERTY (/works): no property 'genre' on \
             /works; its properties: id, author_id, title, kind, lines. Spell \
             it another way: man UNKNOWN_PROPERTY"
        ]
    );
    assert_eq!(
        q.line("/places/* @| count"),
        vec![
            "0",
            "warning UNKNOWN_TABLE (/places): '/places' names no table; the \
             tables there: authors, works. Name what is there: man \
             UNKNOWN_TABLE"
        ]
    );
    assert_eq!(
        q.line("/works/*[::lines > 10000] @| count"),
        vec![
            "2",
            "warning SOURCE_CHANGED (mount): the database's catalog is no \
             longer the one this session read at the mount: the table 'works' \
             has the columns id, author_id, title, genre, lines, where the \
             session holds id, author_id, title, kind, lines; what the \
             session holds of the database may be stale, its catalog \
             included. Remount to read it again: man SOURCE_CHANGED"
        ]
    );
    assert_eq!(
        q.line("remount"),
        vec!["remounted: / (an apex mount: the one source is the root)"]
    );
    assert_eq!(q.line(new), vec!["3"]);
    assert_eq!(q.line("/places/* @| count"), vec!["1"]);
    assert_eq!(
        q.line(old),
        vec![
            "0",
            "warning UNKNOWN_PROPERTY (/works): no property 'kind' on /works; \
             its properties: id, author_id, title, genre, lines. Spell it \
             another way: man UNKNOWN_PROPERTY"
        ]
    );
}
/// A column renamed in the file under a session that holds nothing
/// of its table: the engine's read names the columns the session
/// read at the mount, the one that is gone among them, and SQLite
/// refuses it as a server does, so the line is refused and says how
/// the database is read again. (The read was not refused: SQLite
/// took the name in double quotes for a text, `/works/1::kind`
/// answered `kind`, and `/works/*[::kind = "epic"] @| count`
/// answered 0 under the warning.)
#[test]
fn a_gone_column_is_refused_at_the_prompt_until_remount() {
    let dir = fixture("gone");
    let mut q = Quai::over(&dir, &[]);
    // (the mount stands before the file moves)
    assert_eq!(q.line(r#"^ | "ready""#), vec!["ready"]);
    rusqlite::Connection::open(dir.join("works.db"))
        .unwrap()
        .execute_batch("ALTER TABLE works RENAME COLUMN kind TO genre;")
        .unwrap();
    assert_eq!(
        q.line("/works/1::kind"),
        vec![
            "error REFUSED (query): refused: loading table 'works': sqlite: \
             no such column: \"kind\"; the database's catalog is no longer \
             the one this session read at the mount: the table 'works' has \
             the columns id, author_id, title, genre, lines, where the \
             session holds id, author_id, title, kind, lines; what the \
             session holds of the database may be stale, its catalog \
             included: 'remount' reads the database again"
        ]
    );
    assert_eq!(
        q.line(r#"/works/*[::kind = "epic"] @| count"#),
        vec![
            "error REFUSED (query): refused: loading table 'works': sqlite: \
             no such column: \"kind\"; the database's catalog is no longer \
             the one this session read at the mount: the table 'works' has \
             the columns id, author_id, title, genre, lines, where the \
             session holds id, author_id, title, kind, lines; what the \
             session holds of the database may be stale, its catalog \
             included: 'remount' reads the database again"
        ]
    );
    assert_eq!(
        q.line("/works/1::title"),
        vec![
            "error REFUSED (query): refused: loading table 'works': sqlite: \
             no such column: \"kind\"; the database's catalog is no longer \
             the one this session read at the mount: the table 'works' has \
             the columns id, author_id, title, genre, lines, where the \
             session holds id, author_id, title, kind, lines; what the \
             session holds of the database may be stale, its catalog \
             included: 'remount' reads the database again"
        ]
    );
    assert_eq!(q.line("/authors/1::name"), vec!["Homer"]);
    assert_eq!(
        q.line("remount"),
        vec!["remounted: / (an apex mount: the one source is the root)"]
    );
    assert_eq!(q.line("/works/1::genre"), vec!["epic"]);
    assert_eq!(q.line("/works/1::title"), vec!["Iliad"]);
}
