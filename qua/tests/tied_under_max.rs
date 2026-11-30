//! The proximal reach under `max:` keeps every walk that ties (spec:
//! A budget: "Walks that tie are answers alike", "`?` keeps, per
//! thread, the walks of least cost that have a survivor ... every
//! walk of that cost"; ruling 2026-11-10). Two roads to Susa meet at
//! Arbela, one with its longest stage early and one with it late:
//! both have a longest stage of 137 parasangs. The plain walk and the
//! distal reach answered both, the proximal reach one: it searched by
//! total, settling Arbela at its least and never making the dearer
//! arrival, which under the extreme leg ties at the end (lang's
//! finding of 2026-11-29, from the manual's review).

use std::path::{Path, PathBuf};

fn fixture() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-tied-max-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("roads.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE stations (id INTEGER PRIMARY KEY, name TEXT);
         CREATE TABLE stages (id INTEGER PRIMARY KEY, from_id INTEGER, to_id INTEGER,
                              distance TEXT);
         INSERT INTO stations VALUES (1,'Sardis'),(2,'Gordium'),(3,'Tarsus'),(4,'Arbela'),
                                     (5,'Susa'),(6,'Issus');
         INSERT INTO stages VALUES (1,1,2,'137 parasang'),(2,2,4,'10 parasang'),
                                   (3,1,3,'10 parasang'),(4,3,6,'15 parasang'),
                                   (5,6,4,'20 parasang'),(6,4,5,'137 parasang');",
    )
    .unwrap();
    std::fs::write(
        dir.join("roads.model"),
        "unit parasang, parasangs = 5550 m;\n\
         ref /stages/*::from_id --> /stations/*[::id = $];\n\
         ref /stages/*::to_id --> /stations/*[::id = $];\n\
         edge /stages/*: ::from_id -- ::to_id as stage weights(::distance);\n",
    )
    .unwrap();
    dir
}

fn qua(dir: &Path, query: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(["--model", "roads.model", query, "roads.db"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{query}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .replace('\n', " ")
}

#[test]
fn every_reach_answers_both_roads_that_tie() {
    let d = fixture();
    let both = "%(longest = 137_parasang; steps = 3) %(longest = 137_parasang; steps = 4)";
    for reach in ["", "?", "!"] {
        assert_eq!(
            qua(
                &d,
                &format!(
                    r#"/stations/1(->stage){{max:*_parasang}}[::name = "Susa"]{reach} | %(longest = $total; $steps)"#
                )
            ),
            both,
            "reach '{reach}'"
        );
    }
    // where the walks do not tie the proximal reach keeps the least:
    // to Arbela by the short stages, 20 against 137
    assert_eq!(
        qua(
            &d,
            r#"/stations/1(->stage){max:*_parasang}[::name = "Arbela"]? | %(longest = $total; $steps)"#
        ),
        "%(longest = 20_parasang; steps = 3)"
    );
    // and under the sum it searches by total as before: one road
    assert_eq!(
        qua(
            &d,
            r#"/stations/1(->stage){*_parasang}[::name = "Susa"]? | %($total; $steps)"#
        ),
        "%(total = 182_parasang; steps = 4)"
    );
}
