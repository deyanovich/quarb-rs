//! A session's statements on the SQL servers, gated on the test
//! databases: set `QUARB_PG`, `QUARB_MYSQL`, `QUARB_MSSQL`,
//! `QUARB_ORACLE` (a schema of quoted lower-case names) or
//! `QUARB_ORACLE_CAPS` (an ordinary schema) to a connection string
//! for a database loaded with the music fixture
//! (`scripts/test-dbs`), and run with
//! `cargo test -p quai --test live_statements -- --ignored`.
//! A server whose variable is not set is not asked.
//!
//! What a server shows that a SQLite file cannot: the door of a
//! session's line over the adapter's own connection and the catalog
//! it read at the mount, in each server's dialect and types
//! (`SQL-OPTIMIZATION.md`, section 7, item 6). The session is the
//! one `quai` runs its lines in (`quarb_session`), asked here line
//! by line.
use quarb_session::doc::Doc;
use quarb_session::{Cell, LocalExecutor, MemStore, Options, Session};
use std::path::Path;

/// The variable that names a server's music database, and the
/// server as a failure names it.
const SERVERS: &[(&str, &str)] = &[
    ("QUARB_PG", "PostgreSQL"),
    ("QUARB_MYSQL", "MySQL"),
    ("QUARB_MSSQL", "SQL Server"),
    ("QUARB_ORACLE", "Oracle, quoted lower-case names"),
    ("QUARB_ORACLE_CAPS", "Oracle, an ordinary schema"),
];

/// The schema whose tables no statement can name: their names were
/// written in quotes, in lower case, and Oracle reads a bare name in
/// capitals (`NAME_NOT_PUSHED`). A one-shot run scans it, and so does
/// a session.
const QUOTED: &str = "Oracle, quoted lower-case names";

fn servers() -> Vec<(&'static str, String)> {
    SERVERS
        .iter()
        .filter_map(|(variable, name)| Some((*name, std::env::var(variable).ok()?)))
        .collect()
}

/// A session over `target` at the info level: the planner's account
/// is among each line's diagnostics.
fn session(target: &str) -> Session {
    let executor = LocalExecutor::new(
        Doc::open(Path::new(target), &Options::default()).unwrap(),
        (1_753_500_000, 0),
        false,
    );
    executor.session().borrow_mut().diagnostics = quarb::Severity::Info;
    Session::new(Box::new(executor), Box::new(MemStore))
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

/// One of the lists the reference tool's live test asks of every
/// server (`qua/tests/live_sql`, one JSON string a line): the queries
/// the documents ask of the music database, or the ones that answer
/// rows by a `top`, a `bottom` or a cut. Nothing where the checkout
/// has none (a packaged crate).
fn listed(name: &str) -> Option<Vec<String>> {
    let lists = Path::new(env!("CARGO_MANIFEST_DIR")).join("../qua/tests/live_sql");
    let list = std::fs::read_to_string(lists.join(name)).ok()?;
    Some(
        list.lines()
            .map(str::trim)
            .filter(|line| line.len() > 2)
            .map(json_string)
            .collect(),
    )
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

/// The documents' queries, each as a line of one session over each
/// server and of the engine alone over a mount of its own: a
/// statement sent from a session changes what is read, and never
/// what is answered or warned of. The lines of a session follow one
/// another, so the later ones meet what the earlier ones left held;
/// they are asked in two orders, the documents' queries first and
/// the ones that answer rows by a `top` or a cut first, which send
/// their conditions ahead while the tables are not yet held. No
/// address is printed: a failure names the server and the query.
#[test]
#[ignore = "needs the SQL test servers' variables"]
fn the_documents_queries_answer_in_a_session_as_the_engine_answers() {
    let (Some(music), Some(top_rows)) = (listed("music.jsonl"), listed("top_rows.jsonl")) else {
        return;
    };
    assert_eq!((music.len(), top_rows.len()), (121, 28));
    let run = quarb::Run {
        now: Some((1_753_500_000, 0)),
        ..quarb::Run::ambient()
    };
    let mut failures = Vec::new();
    for (name, target) in servers() {
        for order in [[&music, &top_rows], [&top_rows, &music]] {
            let s = session(&target);
            let engine = Doc::open(Path::new(&target), &Options::default()).unwrap();
            // the lines a whole plan answered, and those whose
            // conditions went ahead
            let (mut whole, mut ahead) = (0, 0);
            for query in order.into_iter().flatten() {
                let line = s.eval(query);
                // (a line that is refused is told nothing)
                if line.is_ok() {
                    let (plan, conditions) = sent(&s);
                    whole += usize::from(plan);
                    ahead += usize::from(conditions);
                }
                let in_session = shown(line, &s.diagnostics());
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
                    failures.push(
                        format!(
                            "{name}: {query}\n  in a session: {in_session}\n  the engine:   \
                             {alone}"
                        )
                        .replace(&target, "<target>"),
                    );
                }
            }
            println!("{name}: a whole plan for {whole} lines, conditions ahead for {ahead}");
            if (whole == 0) != (name == QUOTED) {
                failures.push(format!("{name}: a whole plan for {whole} lines"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The note's cells on each server (section 4.5): the filtered count
/// read `tracks` whole at first touch, and is now the statement a
/// one-shot run sends, with nothing of the table held after it; a
/// condition before a reference reads the rows it keeps, and each
/// row referred to by its key. Once the table is held whole a
/// condition before rows sends nothing, and a whole plan is sent all
/// the same: its answer is the database's as it stands.
#[test]
#[ignore = "needs the SQL test servers' variables"]
fn a_filter_line_sends_its_statement_and_reads_no_table() {
    for (name, target) in servers() {
        let s = session(&target);
        let answer = |line: &str| -> Vec<String> {
            let cells = s.eval(line).unwrap_or_else(|e| {
                panic!(
                    "{name}: {line}: {}",
                    format!("{e:#}").replace(&target, "<target>")
                )
            });
            cells.iter().map(Cell::display).collect()
        };
        // what the line sent: a whole plan, its conditions ahead
        let sent = || match sent(&s) {
            (true, _) => "a whole plan",
            (false, true) => "its conditions",
            (false, false) => "nothing",
        };
        let held = |table: &str| {
            format!(
                "{} rows, whole: {}",
                answer(&format!("/{table}:::n-loaded"))[0],
                answer(&format!("/{table}:::loaded"))[0]
            )
        };
        // (where no statement can name the tables, the engine reads
        // them, as it did)
        let named = name != QUOTED;
        assert_eq!(
            answer("/tracks/*[::price < 1] @| count"),
            vec!["3"],
            "{name}"
        );
        assert_eq!(
            sent(),
            if named { "a whole plan" } else { "nothing" },
            "{name}"
        );
        assert_eq!(
            held("tracks"),
            if named {
                "0 rows, whole: false"
            } else {
                "7 rows, whole: true"
            },
            "{name}"
        );
        assert_eq!(
            answer("/tracks/*[::secs > 450]::album_id-->::title"),
            vec!["The Planets", "The Planets", "Quartets"],
            "{name}"
        );
        assert_eq!(
            sent(),
            if named { "its conditions" } else { "nothing" },
            "{name}"
        );
        assert_eq!(
            held("tracks"),
            if named {
                "3 rows, whole: false"
            } else {
                "7 rows, whole: true"
            },
            "{name}"
        );
        assert_eq!(held("albums"), "2 rows, whole: false", "{name}");
        // the engine's own over the mount, as it was: the table whole
        assert_eq!(answer("/tracks/*").len(), 7, "{name}");
        assert_eq!(held("tracks"), "7 rows, whole: true", "{name}");
        // held whole, the table is listed from what is held
        assert_eq!(
            answer("/tracks/*[::secs > 450]"),
            vec!["/tracks/2", "/tracks/3", "/tracks/7"],
            "{name}"
        );
        assert_eq!(sent(), "nothing", "{name}");
        // and a whole plan is sent whatever the session holds
        assert_eq!(
            answer("/tracks/*[::secs > 450]::title"),
            vec!["Venus", "Jupiter", "Quartet No.4"],
            "{name}"
        );
        assert_eq!(
            sent(),
            if named { "a whole plan" } else { "nothing" },
            "{name}"
        );
    }
}
