//! A session over a database sends statements as a one-shot run
//! does (`SQL-OPTIMIZATION.md`, section 7, item 6; the user's ruling
//! of 2026-12-21 on IM104: "(a), and I would add that if an
//! inconsistency is detected, a warning should be issued suggesting
//! to remount the db as the catalog might be stale").
//!
//! The names a line's statement is made of are the session's, over a
//! file as over a server (the user's ruling of 2026-12-23, L119):
//! "the tables and the columns that a session knows of a source are
//! the ones it read at the mount, until remount, whatever the kind
//! of the source" (spec: The session's sources).
//!
//! What a line sent is read off the mount itself: `:::n-loaded` is
//! the rows the session holds of a table and `:::loaded` whether it
//! holds the table whole, and neither reads anything; and off the
//! planner's account at the info level, which names each statement
//! as the reference tool's does.
#![cfg(feature = "native")]
use quarb_session::doc::Doc;
use quarb_session::{Cell, LocalExecutor, MemStore, MountSpec, Options, Session};
use std::path::{Path, PathBuf};

/// Epics, a didactic poem and odes, and who made them.
const WORKS: &str = "CREATE TABLE authors (id INTEGER PRIMARY KEY, name TEXT, city TEXT);
     INSERT INTO authors VALUES (1, 'Homer', 'Chios'), (2, 'Hesiod', 'Ascra'),
       (3, 'Sappho', 'Lesbos'), (4, 'Pindar', 'Thebes');
     CREATE TABLE works (id INTEGER PRIMARY KEY,
       author_id INTEGER REFERENCES authors(id), title TEXT, kind TEXT, lines INTEGER);
     INSERT INTO works VALUES (1, 1, 'Iliad', 'epic', 15693), (2, 1, 'Odyssey', 'epic', 12109),
       (3, 2, 'Theogony', 'epic', 1022), (4, 2, 'Works and Days', 'didactic', 828),
       (5, 3, 'Ode to Aphrodite', 'lyric', 28), (6, 4, 'First Olympian', 'lyric', 116);";

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-statements-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("works.db")).unwrap();
    db.execute_batch(WORKS).unwrap();
    dir
}

/// A session over `doc`, at the info level: the planner's account is
/// among each line's diagnostics.
fn session_of(doc: Doc) -> Session {
    let executor = LocalExecutor::new(doc, (1_753_500_000, 0), false);
    executor.session().borrow_mut().diagnostics = quarb::Severity::Info;
    Session::new(Box::new(executor), Box::new(MemStore))
}

fn session(db: &Path) -> Session {
    session_of(Doc::open(db, &Options::default()).unwrap())
}

/// A line's answer as a terminal prints it, the line then filed as
/// the session files it.
fn answer(s: &mut Session, line: &str) -> Vec<String> {
    let cells = s.eval(line).unwrap_or_else(|e| panic!("{line}: {e:#}"));
    let out = cells.iter().map(Cell::display).collect();
    s.commit(line, cells);
    out
}

/// What the line last run was told, each as its line without the
/// door to its page.
fn told(s: &Session) -> Vec<String> {
    s.diagnostics().iter().map(|d| d.head()).collect()
}

/// The rows the session holds of a table and whether it holds the
/// table whole, asked of the mount, which reads nothing for it.
fn held(s: &Session, table: &str) -> String {
    let ask = |key: &str| s.eval(&format!("/{table}:::{key}")).unwrap()[0].display();
    format!("{} rows, whole: {}", ask("n-loaded"), ask("loaded"))
}

/// A refused line is told nothing: what the session answered for its
/// diagnostics after a refusal was what the line before had been
/// told.
#[test]
fn a_refused_line_is_told_nothing_of_the_line_before() {
    let dir = fixture("nothing");
    let mut s = session(&dir.join("works.db"));
    assert_eq!(answer(&mut s, "/works/* @| count"), vec!["6"]);
    assert_eq!(
        told(&s),
        vec!["info PUSHED (query): pushdown: SELECT COUNT(*) FROM works"]
    );
    let refused = s.eval("/works/* | nosuch").expect_err("a refused line");
    assert_eq!(
        format!("{refused:#}"),
        "parse error: 'nosuch' is not a command ('qua man' lists the commands) (at character 12)"
    );
    assert_eq!(told(&s), Vec::<String>::new());
    // the next line that answers is told its own
    assert_eq!(answer(&mut s, "/authors/* @| count"), vec!["4"]);
    assert_eq!(
        told(&s),
        vec!["info PUSHED (query): pushdown: SELECT COUNT(*) FROM authors"]
    );
}

/// The note's cells (section 4.5): a count, a filtered count, a
/// reference under a filter, a filter again. The filtered count read
/// the table whole at first touch; it is the statement a one-shot run
/// sends, and nothing of the table is held after it.
#[test]
fn a_filter_line_sends_its_statement_and_reads_no_table() {
    let dir = fixture("count");
    let mut s = session(&dir.join("works.db"));
    assert_eq!(answer(&mut s, "/works/* @| count"), vec!["6"]);
    assert_eq!(
        told(&s),
        vec!["info PUSHED (query): pushdown: SELECT COUNT(*) FROM works"]
    );
    assert_eq!(held(&s, "works"), "0 rows, whole: false");
    assert_eq!(
        answer(&mut s, r#"/works/*[::kind = "epic"] @| count"#),
        vec!["3"]
    );
    assert_eq!(
        told(&s),
        vec!["info PUSHED (query): pushdown: SELECT COUNT(*) FROM works WHERE works.kind = 'epic'"]
    );
    assert_eq!(held(&s, "works"), "0 rows, whole: false");
    // a reference under a condition: the condition goes ahead, the
    // rows it keeps are read, and each author by its key
    assert_eq!(
        answer(&mut s, r#"/works/*[::lines > 10000]::author_id-->::name"#),
        vec!["Homer", "Homer"]
    );
    assert_eq!(
        told(&s),
        vec![
            "info WALK_NOT_PUSHED (query): navigation beyond /table/* (SQL \
             sees tables and rows); scanning",
            "info PUSHED (prefilter): partial pushdown: WHERE works.lines > \
             10000 on works; the rest scans the filtered set"
        ]
    );
    assert_eq!(held(&s, "works"), "2 rows, whole: false");
    assert_eq!(held(&s, "authors"), "1 rows, whole: false");
    // a sum and a fold, each one statement
    assert_eq!(
        answer(&mut s, r#"/works/*[::kind = "lyric"]::lines @| sum"#),
        vec!["144"]
    );
    assert_eq!(
        told(&s),
        vec![
            "info PUSHED (query): pushdown: SELECT SUM(works.lines) FROM \
             works WHERE works.kind = 'lyric'"
        ]
    );
    assert_eq!(
        answer(&mut s, "/works/* @|{.::kind} %($.kind; n = count)"),
        vec![
            "%(kind = \"epic\"; n = 3)",
            "%(kind = \"didactic\"; n = 1)",
            "%(kind = \"lyric\"; n = 2)"
        ]
    );
    assert_eq!(
        told(&s),
        vec![
            "info PUSHED (query): pushdown: SELECT works.kind, COUNT(*) AS n \
             FROM works GROUP BY works.kind COLLATE BINARY ORDER BY \
             MIN(works.id)",
            "info PUSHED (query): the plan is keyed by kind, which is no \
             numeric column, and reads no value: where its texts write \
             numbers the scan says so (NUMBERS_AS_TEXT) and a plan cannot; \
             '--no-pushdown' scans"
        ]
    );
    // a line recalled, and one built on it, are planned as written out
    assert_eq!(answer(&mut s, "&2"), vec!["3"]);
    assert_eq!(
        told(&s),
        vec!["info PUSHED (query): pushdown: SELECT COUNT(*) FROM works WHERE works.kind = 'epic'"]
    );
    assert_eq!(held(&s, "works"), "2 rows, whole: false");
}

/// What a statement cannot answer stays the engine's, in a session
/// as in a one-shot run: a value filed in the session's memory, a
/// read of it, a line under the provenance layer, a budget, a model.
/// Under each the line answers as it did and says why nothing, or
/// only its condition, went ahead.
#[test]
fn what_stays_the_engines_stays() {
    let dir = fixture("stays");
    let db = dir.join("works.db");
    let mut s = session(&db);
    // a push into the session's memory is the engine's to make
    assert!(answer(&mut s, r#"/works/*[::kind = "epic"] @| count | ,n"#).is_empty());
    assert_eq!(
        told(&s),
        vec![
            "info OPERATOR_NOT_PUSHED (query): the 'session-push' command \
             (windows, subcontexts and pushes are Quarb-side state); scanning",
            "info PUSHED (prefilter): partial pushdown: WHERE works.kind = \
             'epic' on works; the rest scans the filtered set"
        ]
    );
    assert_eq!(answer(&mut s, "^ | $,n"), vec!["3"]);
    assert_eq!(answer(&mut s, "/works/*[::id > $,n] @| count"), vec!["3"]);
    assert_eq!(
        told(&s),
        vec![
            "info STATE_NOT_PUSHED (query): the 'session-read' operand \
             (pushed values, topics and captures are Quarb-side state); \
             scanning"
        ]
    );
    // the layer: the rows have nodes behind them, and the condition
    // may still go ahead
    assert_eq!(
        answer(
            &mut s,
            r#"session(--prov) | /works/*[::kind = "lyric"] @| count"#
        ),
        vec!["2"]
    );
    assert_eq!(
        told(&s),
        vec![
            "info OPTION_NOT_PUSHED (query): the query is not pushed whole \
             under --prov: its rows would have no node behind them. A filter \
             of the store may still be pushed",
            "info WALK_NOT_PUSHED (prefilter): navigation beyond /table/* \
             (SQL sees tables and rows); scanning"
        ]
    );
    assert_eq!(
        answer(
            &mut s,
            r#"session(--prov=off) | /works/*[::kind = "lyric"] @| count"#
        ),
        vec!["2"]
    );
    // a budget prices the engine's plan of the line
    let mut s = session(&db);
    s.set_budget(Some(quarb::plan::Budget::parse("nodes=1000").unwrap()));
    assert_eq!(
        answer(&mut s, r#"/works/*[::kind = "epic"] @| count"#),
        vec!["3"]
    );
    assert_eq!(
        told(&s),
        vec!["info OPTION_NOT_PUSHED (query): nothing is pushed under --budget; scanning"]
    );
    // a model's view is none a statement sees
    let model = quarb_model::parse_model("property /works/*::place<int> = ::id;\n").unwrap();
    let executor = LocalExecutor::new(
        Doc::open(&db, &Options::default()).unwrap(),
        (1_753_500_000, 0),
        false,
    )
    .with_model(Some(model));
    executor.session().borrow_mut().diagnostics = quarb::Severity::Info;
    let mut s = Session::new(Box::new(executor), Box::new(MemStore));
    assert_eq!(
        answer(&mut s, r#"/works/*[::kind = "epic"] @| count"#),
        vec!["3"]
    );
    assert_eq!(
        told(&s),
        vec!["info OPTION_NOT_PUSHED (query): nothing is pushed under --model; scanning"]
    );
    // under a name beside other sources a one-shot run sends no
    // statement, and neither does a session
    let doc = Doc::mount_specs(
        &[MountSpec::stated("lib", &db.to_string_lossy())],
        &Options::default(),
    )
    .unwrap();
    let mut s = session_of(doc);
    assert_eq!(
        answer(&mut s, r#"/lib/works/*[::kind = "epic"] @| count"#),
        vec!["3"]
    );
    assert_eq!(told(&s), Vec::<String>::new());
    assert_eq!(held(&s, "lib/works"), "6 rows, whole: true");
}

/// The rows a session holds stay as they were read, and a line that
/// meets one of them changed in the database warns: "if an
/// inconsistency is detected, a warning should be issued suggesting
/// to remount the db as the catalog might be stale". The warning
/// suggests reading the database again, which `remount` does: a host
/// makes the session a new executor over the sources read anew.
#[test]
fn a_row_held_stays_and_a_line_that_meets_it_changed_warns() {
    let dir = fixture("rows");
    let db = dir.join("works.db");
    let mut s = session(&db);
    // a line no statement answers whole (a reference in its record):
    // its condition goes ahead, and the rows it keeps are held
    let line = r#"/works/*[::kind = "epic"] | %(::id; ::lines; by = ::author_id-->::name)"#;
    assert_eq!(
        answer(&mut s, line),
        vec![
            "%(id = 1; lines = 15693; by = \"Homer\")",
            "%(id = 2; lines = 12109; by = \"Homer\")",
            "%(id = 3; lines = 1022; by = \"Hesiod\")"
        ]
    );
    assert_eq!(
        told(&s),
        vec![
            "info RESOLUTION_NOT_PUSHED (query): a '-->' resolution outside \
             what a plan follows, which is one reference of one step, \
             compared in a condition of the query's own table (a chain, a \
             condition on the step, arithmetic over it and two references in \
             one comparison stay with the engine) — spell the join with '<=>' \
             to export it; scanning",
            "info PUSHED (prefilter): partial pushdown: WHERE works.kind = \
             'epic' on works; the rest scans the filtered set"
        ]
    );
    assert_eq!(held(&s, "works"), "3 rows, whole: false");
    // the database moves under the session: a count corrected, an
    // epic added
    let other = rusqlite::Connection::open(&db).unwrap();
    other
        .execute_batch(
            "UPDATE works SET lines = 15694 WHERE id = 1;
             INSERT INTO works VALUES (7, 2, 'Shield of Heracles', 'epic', 480);",
        )
        .unwrap();
    // the rows of the line are read again under its condition: the
    // one held stays as it was read, the new one is the database's,
    // and the line says that the two have parted
    assert_eq!(
        answer(&mut s, line),
        vec![
            "%(id = 1; lines = 15693; by = \"Homer\")",
            "%(id = 2; lines = 12109; by = \"Homer\")",
            "%(id = 3; lines = 1022; by = \"Hesiod\")",
            "%(id = 7; lines = 480; by = \"Hesiod\")"
        ]
    );
    assert_eq!(
        told(&s),
        vec![
            "info RESOLUTION_NOT_PUSHED (query): a '-->' resolution outside \
             what a plan follows, which is one reference of one step, \
             compared in a condition of the query's own table (a chain, a \
             condition on the step, arithmetic over it and two references in \
             one comparison stay with the engine) — spell the join with '<=>' \
             to export it; scanning",
            "info PUSHED (prefilter): partial pushdown: WHERE works.kind = \
             'epic' on works; the rest scans the filtered set",
            "warning SOURCE_CHANGED (mount): a row of the table 'works' is in \
             the database with other values than this session holds (/works/1, \
             column 'lines'), and the session keeps what it first read; what \
             the session holds of the database may be stale, its catalog \
             included"
        ]
    );
    assert_eq!(held(&s, "works"), "4 rows, whole: false");
    // a statement's own answer is the database's as it stands, and
    // meets no row of the session
    assert_eq!(
        answer(&mut s, r#"/works/*[::kind = "epic"]::lines @| sum"#),
        vec!["29305"]
    );
    assert_eq!(
        told(&s),
        vec![
            "info PUSHED (query): pushdown: SELECT SUM(works.lines) FROM \
             works WHERE works.kind = 'epic'"
        ]
    );
    // the row by its key is the one held
    assert_eq!(answer(&mut s, "/works/1::lines"), vec!["15693"]);
    // the table read whole, by a line no statement answers: the row
    // held stays again, and is met again
    assert_eq!(answer(&mut s, "/works/*").len(), 7);
    assert_eq!(
        told(&s),
        vec![
            "warning SOURCE_CHANGED (mount): a row of the table 'works' is in \
             the database with other values than this session holds (/works/1, \
             column 'lines'), and the session keeps what it first read; what \
             the session holds of the database may be stale, its catalog \
             included"
        ]
    );
    assert_eq!(held(&s, "works"), "7 rows, whole: true");
    // held whole, the table is listed from what is held: the line's
    // condition sends nothing ahead, a row changed since is not read,
    // and nothing is met
    other
        .execute_batch("UPDATE works SET lines = 1 WHERE id = 2;")
        .unwrap();
    assert_eq!(
        answer(&mut s, line),
        vec![
            "%(id = 1; lines = 15693; by = \"Homer\")",
            "%(id = 2; lines = 12109; by = \"Homer\")",
            "%(id = 3; lines = 1022; by = \"Hesiod\")",
            "%(id = 7; lines = 480; by = \"Hesiod\")"
        ]
    );
    assert_eq!(
        told(&s),
        vec![
            "info RESOLUTION_NOT_PUSHED (query): a '-->' resolution outside \
             what a plan follows, which is one reference of one step, \
             compared in a condition of the query's own table (a chain, a \
             condition on the step, arithmetic over it and two references in \
             one comparison stay with the engine) — spell the join with '<=>' \
             to export it; scanning"
        ]
    );
    // read again, as `remount` reads it: the database as it stands
    let memory = s.session_memory().unwrap();
    let executor = LocalExecutor::new(
        Doc::open(&db, &Options::default()).unwrap(),
        (1_753_500_000, 0),
        false,
    )
    .with_session(memory);
    s.set_executor(Box::new(executor));
    assert_eq!(
        answer(&mut s, line),
        vec![
            "%(id = 1; lines = 15694; by = \"Homer\")",
            "%(id = 2; lines = 1; by = \"Homer\")",
            "%(id = 3; lines = 1022; by = \"Hesiod\")",
            "%(id = 7; lines = 480; by = \"Hesiod\")"
        ]
    );
    assert_eq!(
        told(&s),
        vec![
            "info RESOLUTION_NOT_PUSHED (query): a '-->' resolution outside \
             what a plan follows, which is one reference of one step, \
             compared in a condition of the query's own table (a chain, a \
             condition on the step, arithmetic over it and two references in \
             one comparison stay with the engine) — spell the join with '<=>' \
             to export it; scanning",
            "info PUSHED (prefilter): partial pushdown: WHERE works.kind = \
             'epic' on works; the rest scans the filtered set"
        ]
    );
}

/// A catalog that is no longer the one the session read: the session
/// holds the tables and the columns it read at the mount, whatever
/// the kind of the source, and a plan names only those. A line that
/// meets the database listing others, by a statement or a read that
/// the database refuses or by rows read of a file, warns and suggests
/// reading it again; a name made since the mount is unknown.
#[test]
fn a_stale_catalog_warns() {
    let dir = fixture("catalog");
    let db = dir.join("works.db");
    let mut s = session(&db);
    // the session holds `works` whole, and none of `authors`
    assert_eq!(answer(&mut s, "/works/* @| count | ,all").len(), 0);
    assert_eq!(held(&s, "works"), "6 rows, whole: true");
    let other = rusqlite::Connection::open(&db).unwrap();
    other
        .execute_batch(
            "ALTER TABLE works RENAME COLUMN kind TO genre;
             ALTER TABLE authors RENAME COLUMN city TO polis;
             CREATE TABLE places (id INTEGER PRIMARY KEY, name TEXT);
             INSERT INTO places VALUES (1, 'Chios');",
        )
        .unwrap();
    // a line over the column that is gone: its plan is made of the
    // catalog the session holds, the database refuses the statement,
    // the session answers from the rows it holds, and the line says
    // that the catalog has moved
    assert_eq!(
        answer(&mut s, r#"/works/*[::kind = "epic"] @| count"#),
        vec!["3"]
    );
    assert_eq!(
        told(&s),
        vec![
            "info STATEMENT_NOT_PUSHED (query): the plan was not executed \
             (sqlite: no such column: works.kind in SELECT COUNT(*) FROM \
             works WHERE works.kind = 'epic' at offset 33); scanning — the \
             plan: SELECT COUNT(*) FROM works WHERE works.kind = 'epic'",
            "warning SOURCE_CHANGED (mount): the database's catalog is no \
             longer the one this session read at the mount: the table 'works' \
             has the columns id, author_id, title, genre, lines, where the \
             session holds id, author_id, title, kind, lines; what the \
             session holds of the database may be stale, its catalog included"
        ]
    );
    // a line over the column that is new: the name is unknown to a
    // plan as it is to the session's tree, until the database is read
    // again (the user's ruling of 2026-12-23, L119). Nothing of the
    // database is read or refused, and the line is told of no change
    assert_eq!(
        answer(&mut s, r#"/works/*[::genre = "epic"] @| count"#),
        vec!["0"]
    );
    assert_eq!(
        told(&s),
        vec![
            "info STATEMENT_NOT_PUSHED (query): the query names genre, which \
             the catalog does not list under that spelling: the database \
             would resolve the name its own way, where the scan finds no such \
             property; scanning",
            "warning UNKNOWN_PROPERTY (/works): no property 'genre' on \
             /works; its properties: id, author_id, title, kind, lines"
        ]
    );
    // a table that is new is unknown alike
    let asked = match s.eval("/places/* @| count") {
        Ok(cells) => format!(
            "answered {:?}",
            cells.iter().map(Cell::display).collect::<Vec<_>>()
        ),
        Err(e) => format!("refused: {e:#}"),
    };
    assert_eq!(asked, "answered [\"0\"]");
    assert_eq!(
        told(&s),
        vec![
            "info STATEMENT_NOT_PUSHED (query): the query names the table \
             places, which the catalog does not list under that spelling: the \
             database would find it its own way, where the scan finds what is \
             listed; scanning",
            "warning UNKNOWN_TABLE (/places): '/places' names no table; the \
             tables there: authors, works"
        ]
    );
    // a line whose statement the database answers, over a table whose
    // columns it now lists otherwise: the answer is the database's as
    // it stands, and the line is told, as a line is whose rows the
    // engine reads of such a table
    assert_eq!(
        answer(&mut s, "/works/*[::lines > 10000] @| count"),
        vec!["2"]
    );
    assert_eq!(
        told(&s),
        vec![
            "info PUSHED (query): pushdown: SELECT COUNT(*) FROM works WHERE works.lines > 10000",
            "warning SOURCE_CHANGED (mount): the database's catalog is no \
             longer the one this session read at the mount: the table 'works' \
             has the columns id, author_id, title, genre, lines, where the \
             session holds id, author_id, title, kind, lines; what the \
             session holds of the database may be stale, its catalog included"
        ]
    );
    // a table the session has not read, whose column is gone: the
    // statement of the line's plan is refused, and the read is the
    // engine's, by the catalog the session holds. What the database
    // makes of a read that names the column is its own (SQLite reads
    // a name in quotes that is no column as a text, or refuses it,
    // as it was built), and either way the line is told that the
    // catalog has moved, beside its answer or behind its refusal
    let moved = "the table 'authors' has the columns id, name, polis, where the session holds \
                 id, name, city";
    match s.eval("/authors/* | ::city") {
        Ok(_) => assert!(told(&s).iter().any(|d| d.contains(moved)), "{:?}", told(&s)),
        Err(e) => assert!(format!("{e:#}").contains(moved), "{e:#}"),
    }
    // read again: the catalog as it stands
    let mut s = session(&db);
    assert_eq!(
        answer(&mut s, r#"/works/*[::genre = "epic"] @| count"#),
        vec!["3"]
    );
    assert_eq!(
        told(&s),
        vec![
            "info PUSHED (query): pushdown: SELECT COUNT(*) FROM works WHERE works.genre = 'epic'"
        ]
    );
    assert_eq!(answer(&mut s, "/authors/1::polis"), vec!["Chios"]);
}

/// What a line answers, or how it is refused.
fn said(s: &mut Session, line: &str) -> String {
    match s.eval(line) {
        Ok(cells) => {
            let out: Vec<String> = cells.iter().map(Cell::display).collect();
            s.commit(line, cells);
            format!("answered {out:?}")
        }
        Err(e) => format!("{e:#}"),
    }
}

/// A line with no plan has no door, and reads its table by the
/// columns the session's catalog lists. A column that another program
/// has renamed is no column, and SQLite refuses the read as a server
/// refuses it: the line is refused, and its refusal says after its
/// own words that the catalog has moved and how the database is read
/// again. (SQLite took the name in double quotes for a text, so the
/// read was not refused, and `/authors/*[1]::city` answered `city`
/// under the warning. The reader's own row reads of a table take
/// such a name for a name and nothing else now: `quarb-sqlite`,
/// `NamesOnly`.)
#[test]
fn a_line_with_no_plan_over_a_stale_catalog_is_refused() {
    let dir = fixture("noplan");
    let db = dir.join("works.db");
    let mut s = session(&db);
    assert_eq!(answer(&mut s, "/works/*[1]::title"), vec!["Iliad"]);
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch("ALTER TABLE authors RENAME COLUMN city TO town;")
        .unwrap();
    assert_eq!(
        said(&mut s, "/authors/*[1]::city"),
        "refused: loading table 'authors': sqlite: no such column: \"city\"; \
         the database's catalog is no longer the one this session read at the \
         mount: the table 'authors' has the columns id, name, town, where the \
         session holds id, name, city; what the session holds of the database \
         may be stale, its catalog included: 'remount' reads the database \
         again"
    );
    // a line over a column that stands reads the table by every
    // column the session holds of it, and is refused alike
    assert_eq!(
        said(&mut s, "/authors/*[2]::name"),
        "refused: loading table 'authors': sqlite: no such column: \"city\"; \
         the database's catalog is no longer the one this session read at the \
         mount: the table 'authors' has the columns id, name, town, where the \
         session holds id, name, city; what the session holds of the database \
         may be stale, its catalog included: 'remount' reads the database \
         again"
    );
    assert_eq!(held(&s, "authors"), "0 rows, whole: false");
    // a line that reads nothing of the database is told nothing of it
    let take = "info TAKE_NOT_PUSHED (query): an ordinal predicate on rows (SQL rows are \
                unordered; ORDER BY + LIMIT); scanning";
    assert_eq!(answer(&mut s, "/works/*[2]::title"), vec!["Odyssey"]);
    assert_eq!(told(&s), vec![take]);
    // read again (a host's `remount` makes the session an executor
    // over the source read anew), the column is the database's
    let mut s = session(&db);
    assert_eq!(answer(&mut s, "/authors/*[1]::town"), vec!["Chios"]);
    assert_eq!(told(&s), vec![take]);
}

/// A session that holds nothing of a table when another program
/// renames one of its columns: every read of the table by the engine
/// names the columns the session holds, the one that is gone among
/// them, and is refused, whole, under a condition or by key, with
/// the words of a stale catalog; nothing of the table is held after.
/// A line that a statement answers whole reads no column that is
/// gone, answers, and is told. (The reads were not refused: SQLite
/// took `"kind"` for a text, `/works/*[::kind = "epic"] @| count`
/// answered 0, `/works/1::kind` answered `kind`, and the session
/// held six rows with that text for their kind.)
#[test]
fn a_gone_column_is_refused_where_the_session_reads_the_table() {
    let moved = |tag: &str| {
        let dir = fixture(tag);
        let db = dir.join("works.db");
        let s = session(&db);
        assert_eq!(held(&s, "works"), "0 rows, whole: false");
        rusqlite::Connection::open(&db)
            .unwrap()
            .execute_batch("ALTER TABLE works RENAME COLUMN kind TO genre;")
            .unwrap();
        (s, db)
    };
    // the name that is gone, then by key, then the name that is new
    let (mut s, db) = moved("gone-old");
    assert_eq!(
        said(&mut s, r#"/works/*[::kind = "epic"] @| count"#),
        "refused: loading table 'works': sqlite: no such column: \"kind\"; \
         the database's catalog is no longer the one this session read at the \
         mount: the table 'works' has the columns id, author_id, title, \
         genre, lines, where the session holds id, author_id, title, kind, \
         lines; what the session holds of the database may be stale, its \
         catalog included: 'remount' reads the database again"
    );
    assert_eq!(
        said(&mut s, "/works/1::kind"),
        "refused: loading table 'works': sqlite: no such column: \"kind\"; \
         the database's catalog is no longer the one this session read at the \
         mount: the table 'works' has the columns id, author_id, title, \
         genre, lines, where the session holds id, author_id, title, kind, \
         lines; what the session holds of the database may be stale, its \
         catalog included: 'remount' reads the database again"
    );
    assert_eq!(
        said(&mut s, "/works/1::title"),
        "refused: loading table 'works': sqlite: no such column: \"kind\"; \
         the database's catalog is no longer the one this session read at the \
         mount: the table 'works' has the columns id, author_id, title, \
         genre, lines, where the session holds id, author_id, title, kind, \
         lines; what the session holds of the database may be stale, its \
         catalog included: 'remount' reads the database again"
    );
    assert_eq!(
        said(&mut s, r#"/works/*[::genre = "epic"] @| count"#),
        "refused: loading table 'works': sqlite: no such column: \"kind\"; \
         the database's catalog is no longer the one this session read at the \
         mount: the table 'works' has the columns id, author_id, title, \
         genre, lines, where the session holds id, author_id, title, kind, \
         lines; what the session holds of the database may be stale, its \
         catalog included: 'remount' reads the database again"
    );
    assert_eq!(held(&s, "works"), "0 rows, whole: false");
    // another table reads as it did
    assert_eq!(said(&mut s, "/authors/*[1]::name"), "answered [\"Homer\"]");
    // a statement that answers whole, and a condition sent ahead of
    // the engine's read
    let (mut s, _) = moved("gone-filtered");
    assert_eq!(
        said(&mut s, "/works/*[::lines > 10000]::title"),
        "answered [\"Iliad\", \"Odyssey\"]"
    );
    assert_eq!(
        told(&s),
        vec![
            "info PUSHED (query): pushdown: SELECT works.title FROM works \
             WHERE works.lines > 10000 ORDER BY works.id",
            "warning SOURCE_CHANGED (mount): the database's catalog is no \
             longer the one this session read at the mount: the table 'works' \
             has the columns id, author_id, title, genre, lines, where the \
             session holds id, author_id, title, kind, lines; what the \
             session holds of the database may be stale, its catalog included"
        ]
    );
    assert_eq!(
        said(&mut s, "/works/*[::lines > 10000]::author_id-->::name"),
        "refused: loading table 'works': sqlite: no such column: \"kind\"; \
         the database's catalog is no longer the one this session read at the \
         mount: the table 'works' has the columns id, author_id, title, \
         genre, lines, where the session holds id, author_id, title, kind, \
         lines; what the session holds of the database may be stale, its \
         catalog included: 'remount' reads the database again"
    );
    assert_eq!(
        said(&mut s, "/works/*[1]::title"),
        "refused: loading table 'works': sqlite: no such column: \"kind\"; \
         the database's catalog is no longer the one this session read at the \
         mount: the table 'works' has the columns id, author_id, title, \
         genre, lines, where the session holds id, author_id, title, kind, \
         lines; what the session holds of the database may be stale, its \
         catalog included: 'remount' reads the database again"
    );
    assert_eq!(held(&s, "works"), "0 rows, whole: false");
    // read again, the table is the database's
    let mut s = session(&db);
    assert_eq!(answer(&mut s, "/works/1::genre"), vec!["epic"]);
    assert_eq!(
        answer(&mut s, r#"/works/*[::genre = "epic"] @| count"#),
        vec!["3"]
    );
}

/// A read of the engine's that the database refuses, where the
/// database no longer lists the table as the session's catalog does:
/// the line is refused, as it was, and its refusal says after its own
/// words that the catalog has moved and how the database is read
/// again. A refused line shows no diagnostic but its error.
#[test]
fn a_read_refused_under_a_stale_catalog_says_so() {
    let dir = fixture("refused");
    let db = dir.join("works.db");
    let mut s = session(&db);
    assert_eq!(answer(&mut s, "/authors/*").len(), 4);
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch("DROP TABLE works;")
        .unwrap();
    // (rows are asked for, so no statement answers for the line, and
    // it has no condition to send ahead: the engine reads the table)
    let refused = s.eval("/works/*").expect_err("a refused read");
    assert_eq!(
        format!("{refused:#}"),
        "refused: loading table 'works': sqlite: no such table: works; the \
         database's catalog is no longer the one this session read at the \
         mount: it lists no table 'works', which the session holds; what the \
         session holds of the database may be stale, its catalog included: \
         'remount' reads the database again"
    );
    // what the session holds answers as it did
    assert_eq!(answer(&mut s, "/authors/1::name"), vec!["Homer"]);
}

/// A DuckDB file under a session: the door of a line is a connection
/// cloned from the adapter's own (a second opening of the file in
/// the process is refused) that holds the catalog the adapter read
/// at the mount, and the lines send what a one-shot run sends.
#[test]
fn a_duckdb_file_sends_statements_from_a_session() {
    let dir = std::env::temp_dir().join(format!("quarb-statements-{}-duck", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    {
        let db = duckdb::Connection::open(dir.join("works.duckdb")).unwrap();
        db.execute_batch(
            "CREATE TABLE authors (id INTEGER PRIMARY KEY, name VARCHAR, city VARCHAR);
             INSERT INTO authors VALUES (1, 'Homer', 'Chios'), (2, 'Hesiod', 'Ascra'),
               (3, 'Sappho', 'Lesbos'), (4, 'Pindar', 'Thebes');
             CREATE TABLE works (id INTEGER PRIMARY KEY,
               author_id INTEGER REFERENCES authors(id), title VARCHAR, kind VARCHAR,
               lines INTEGER);
             INSERT INTO works VALUES (1, 1, 'Iliad', 'epic', 15693),
               (2, 1, 'Odyssey', 'epic', 12109), (3, 2, 'Theogony', 'epic', 1022),
               (4, 2, 'Works and Days', 'didactic', 828),
               (5, 3, 'Ode to Aphrodite', 'lyric', 28), (6, 4, 'First Olympian', 'lyric', 116);",
        )
        .unwrap();
    }
    let mut s = session(&dir.join("works.duckdb"));
    assert_eq!(
        answer(&mut s, r#"/works/*[::lines > 10000] @| count"#),
        vec!["2"]
    );
    assert_eq!(
        told(&s),
        vec!["info PUSHED (query): pushdown: SELECT COUNT(*) FROM works WHERE works.lines > 10000"]
    );
    assert_eq!(held(&s, "works"), "0 rows, whole: false");
    assert_eq!(
        answer(&mut s, r#"/works/*[::lines > 10000]::author_id-->::name"#),
        vec!["Homer", "Homer"]
    );
    assert_eq!(
        told(&s),
        vec![
            "info WALK_NOT_PUSHED (query): navigation beyond /table/* (SQL \
             sees tables and rows); scanning",
            "info PUSHED (prefilter): partial pushdown: WHERE works.lines > \
             10000 on works; the rest scans the filtered set"
        ]
    );
    assert_eq!(held(&s, "works"), "2 rows, whole: false");
    assert_eq!(held(&s, "authors"), "1 rows, whole: false");
    assert_eq!(
        answer(&mut s, "/works/* @| top(2; ::lines) | ::title"),
        vec!["Iliad", "Odyssey"]
    );
    assert_eq!(
        told(&s),
        vec![
            "info PUSHED (query): pushdown: SELECT works.title FROM works \
             WHERE works.lines IS NOT NULL ORDER BY (works.lines IS NULL), \
             works.lines DESC, \"works\".\"id\" LIMIT 2"
        ]
    );
}

/// The answer of a line and the codes of its warnings, sorted.
fn shown(cells: anyhow::Result<Vec<Cell>>, told: &[quarb::Diagnostic]) -> String {
    let mut codes: Vec<&str> = told
        .iter()
        .filter(|d| d.severity <= quarb::Severity::Warning)
        .map(|d| d.code.as_str())
        .collect();
    codes.sort_unstable();
    match cells {
        Ok(cells) => format!(
            "{:?} {codes:?}",
            cells.iter().map(Cell::display).collect::<Vec<_>>()
        ),
        Err(e) => format!("refused: {e:#}"),
    }
}

/// A JSON string of one line as its text: the quotes off, and the
/// escapes the lists use (a quote, a backslash, a new line) read.
fn json_string(line: &str) -> String {
    let mut text = String::new();
    let mut chars = line[1..line.len() - 1].chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            text.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => text.push('\n'),
            Some(escaped) => text.push(escaped),
            None => {}
        }
    }
    text
}

/// Where a statement of the line last run was sent, by the planner's
/// account: a whole plan (`pushdown: …`), the line's conditions
/// ahead of the engine (`partial pushdown: …`).
fn sent(s: &Session) -> (bool, bool) {
    let told = s.diagnostics();
    let says = |opening: &str| {
        told.iter()
            .any(|d| d.code == quarb::diagnostic::PUSHED && d.message.starts_with(opening))
    };
    (says("pushdown: "), says("partial pushdown: "))
}

/// The documents' queries over the music fixture (`scripts/test-dbs`,
/// and the lists the reference tool's live test asks of every server,
/// `qua/tests/live_sql`), each asked as a line of one session and of
/// the engine alone over a mount of its own: a statement sent from a
/// session changes what is read, and never what is answered or
/// warned of (spec: Execution Strategy and Delegation). The lines of
/// a session follow one another, so the later ones meet what the
/// earlier ones left held; they are asked in two orders, the
/// documents' queries first and the ones that answer rows by a `top`
/// or a cut first, which send their conditions ahead while the
/// tables are not yet held.
///
/// And each asked as the first line of a session of its own, which
/// holds nothing, as a one-shot run holds nothing: a whole plan is
/// sent from the session that stands wherever that one sends it,
/// whatever the session holds; the conditions ahead of a scan are
/// sent from it only for a table it does not hold whole.
#[test]
fn the_documents_queries_answer_in_a_session_as_the_engine_answers() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let read = |path: &str| std::fs::read_to_string(root.join(path)).ok();
    // (a packaged crate has none of the three)
    let (Some(sql), Some(music), Some(top_rows)) = (
        read("scripts/test-dbs/music.sql"),
        read("qua/tests/live_sql/music.jsonl"),
        read("qua/tests/live_sql/top_rows.jsonl"),
    ) else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("quarb-statements-{}-music", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("music.db");
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch(&sql)
        .unwrap();
    // (one JSON string a line)
    let listed = |list: &str| -> Vec<String> {
        list.lines()
            .map(str::trim)
            .filter(|line| line.len() > 2)
            .map(json_string)
            .collect()
    };
    let (music, top_rows) = (listed(&music), listed(&top_rows));
    assert_eq!((music.len(), top_rows.len()), (121, 28));
    let run = quarb::Run {
        now: Some((1_753_500_000, 0)),
        ..quarb::Run::ambient()
    };
    let mut differing = Vec::new();
    let mut counts = Vec::new();
    for order in [[&music, &top_rows], [&top_rows, &music]] {
        let standing = session(&db);
        let engine = Doc::open(&db, &Options::default()).unwrap();
        // the lines a whole plan answered, and those whose conditions
        // went ahead: in the session that stands, and in one of its
        // own
        let (mut whole, mut ahead, mut whole_alone, mut ahead_alone) = (0, 0, 0, 0);
        for query in order.into_iter().flatten() {
            let line = standing.eval(query);
            // (a line that is refused is told nothing, and has sent
            // nothing that answered)
            let from_standing = match &line {
                Ok(_) => sent(&standing),
                Err(_) => (false, false),
            };
            let in_session = shown(line, &standing.diagnostics());
            let alone = match engine.run(query, &run) {
                Ok(out) => {
                    let cells = match out.result {
                        quarb::QueryResult::Nodes(nodes) => nodes
                            .into_iter()
                            .map(|n| Cell::Node(engine.render(n)))
                            .collect(),
                        quarb::QueryResult::Values(values) => {
                            values.into_iter().map(Cell::Value).collect()
                        }
                    };
                    shown(Ok(cells), &out.diagnostics)
                }
                Err(e) => shown(Err(e.into()), &[]),
            };
            if in_session != alone {
                differing.push(format!(
                    "{query}\n  in a session: {in_session}\n  the engine:   {alone}"
                ));
            }
            let first = session(&db);
            let from_first = match first.eval(query) {
                Ok(_) => sent(&first),
                Err(_) => (false, false),
            };
            if from_first.0 != from_standing.0 || (from_standing.1 && !from_first.1) {
                differing.push(format!(
                    "{query}\n  sent from the session that stands (whole, ahead): \
                     {from_standing:?}: {:?}\n  from a session of its own: {from_first:?}: {:?}",
                    told(&standing),
                    told(&first)
                ));
            }
            whole += usize::from(from_standing.0);
            ahead += usize::from(from_standing.1);
            whole_alone += usize::from(from_first.0);
            ahead_alone += usize::from(from_first.1);
        }
        counts.push(format!(
            "whole {whole}, ahead {ahead}; alone: whole {whole_alone}, ahead {ahead_alone}"
        ));
    }
    assert!(differing.is_empty(), "{}", differing.join("\n"));
    assert_eq!(
        counts,
        vec![
            "whole 34, ahead 0; alone: whole 34, ahead 25",
            "whole 34, ahead 11; alone: whole 34, ahead 25"
        ]
    );
}
