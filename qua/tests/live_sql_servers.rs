//! One query, one answer on every database: the documents' queries
//! over the music fixture, asked of SQLite and of each SQL server
//! that is up, by the plan and by the scan.
//!
//! "One query reads a schema on every database" (spec: Names Across
//! Domains). The queries are the 121 the documents ask of their music
//! database (`tests/live_sql/music.jsonl`, one JSON string a line),
//! and the fixture is `scripts/test-dbs/music.sql`, which
//! `scripts/test-dbs.sh up` loads into four servers in local
//! containers. SQLite's answer, made here from the same file, is what
//! each server is held to: the standard output and the codes of what
//! was told, by the plan and under `--no-pushdown`.
//!
//! The servers are named by `QUARB_PG`, `QUARB_MYSQL`, `QUARB_MSSQL`,
//! `QUARB_ORACLE` (a schema of quoted lower-case names) and
//! `QUARB_ORACLE_CAPS` (an ordinary schema, its names stored in
//! capitals), which `~/.local/share/quarb/test-dbs/env.sh` exports.
//! A server whose variable is not set is not asked, and with none set
//! the test passes with nothing asked. Each server is asked on a
//! thread of its own, one query after another.

use std::path::{Path, PathBuf};

/// The variable that names a server's music database, and the
/// server as a failure names it.
const SERVERS: &[(&str, &str)] = &[
    ("QUARB_PG", "PostgreSQL"),
    ("QUARB_MYSQL", "MySQL"),
    ("QUARB_MSSQL", "SQL Server"),
    ("QUARB_ORACLE", "Oracle, quoted lower-case names"),
    ("QUARB_ORACLE_CAPS", "Oracle, an ordinary schema"),
];

/// What a run answered: its standard output, and the codes of what
/// it told, sorted.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Answer {
    out: String,
    codes: Vec<String>,
}

/// The code of a diagnostic's line, `warning NAME (site): …`.
fn code_of(line: &str) -> Option<String> {
    let mut words = line.split(' ');
    if !matches!(words.next()?, "warning" | "error" | "info") {
        return None;
    }
    let code = words.next()?;
    (!code.is_empty()
        && code
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'))
    .then(|| code.to_string())
}

/// One query asked of one target. What the run wrote to standard
/// error is kept as its codes alone, so no address is ever printed.
fn ask(dir: &Path, target: &str, switches: &[&str], query: &str) -> Answer {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .current_dir(dir)
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .args(switches)
        .args([query, target])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let mut codes: Vec<String> = String::from_utf8_lossy(&out.stderr)
        .lines()
        .filter_map(code_of)
        .collect();
    codes.sort();
    Answer {
        out: String::from_utf8_lossy(&out.stdout)
            .trim()
            .replace(target, "<target>"),
        codes,
    }
}

/// The fixture as a SQLite file `music.db` in a directory of its
/// own, or nothing where the checkout has no `scripts/test-dbs`
/// (a packaged crate).
fn sqlite_fixture() -> Option<PathBuf> {
    let sql = Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/test-dbs/music.sql");
    let sql = std::fs::read_to_string(sql).ok()?;
    let dir = std::env::temp_dir().join(format!("quarb-live-sql-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("music.db")).unwrap();
    db.execute_batch(&sql).unwrap();
    Some(dir)
}

#[test]
fn the_documents_queries_answer_alike_on_every_server() {
    let servers: Vec<(&str, String)> = SERVERS
        .iter()
        .filter_map(|(variable, name)| Some((*name, std::env::var(variable).ok()?)))
        .collect();
    if servers.is_empty() {
        return;
    }
    let Some(dir) = sqlite_fixture() else {
        return;
    };
    let listed = |list: &str| -> Vec<String> {
        list.lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    };
    let mut queries = listed(include_str!("live_sql/music.jsonl"));
    assert_eq!(queries.len(), 121);
    // and `top`, `bottom`, a sorted prefix and a cut after conditions
    // that answer rows, which each server is sent a condition on its
    // key for (`top_rows_prefilter.rs`), with references compared in
    // a condition, which each is sent a semi-join for
    // (`reference_semi_join.rs`)
    queries.extend(listed(include_str!("live_sql/top_rows.jsonl")));
    assert_eq!(queries.len(), 149);
    let sqlite = dir.join("music.db");
    let sqlite = sqlite.to_str().unwrap();
    let wanted: Vec<Answer> = queries.iter().map(|q| ask(&dir, sqlite, &[], q)).collect();
    // (the scan of SQLite itself is the plan's: what a server is held
    // to is one answer)
    for (query, want) in queries.iter().zip(&wanted) {
        let scanned = ask(&dir, sqlite, &["--no-pushdown"], query);
        assert_eq!(scanned, *want, "SQLite, scanned: {query}");
    }
    let modes: [(&str, &[&str]); 2] = [("by the plan", &[]), ("scanned", &["--no-pushdown"])];
    let failures: Vec<String> = std::thread::scope(|scope| {
        let asked: Vec<_> = servers
            .iter()
            .map(|(name, target)| {
                let (queries, wanted, dir) = (&queries, &wanted, &dir);
                scope.spawn(move || {
                    let mut failed = Vec::new();
                    for (query, want) in queries.iter().zip(wanted) {
                        for (mode, switches) in modes {
                            let got = ask(dir, target, switches, query);
                            if got != *want {
                                failed.push(format!(
                                    "{name}, {mode}: {query}\n  SQLite: {want:?}\n  here:   {got:?}"
                                ));
                            }
                        }
                    }
                    failed
                })
            })
            .collect();
        asked
            .into_iter()
            .flat_map(|thread| thread.join().unwrap())
            .collect()
    });
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        failures.is_empty(),
        "{} answers differ from SQLite's:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
