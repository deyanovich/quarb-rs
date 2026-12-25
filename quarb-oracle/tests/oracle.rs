//! Live integration tests, gated on a running server: set
//! `QUARB_ORACLE_CAPS` to a connection string for an ordinary schema
//! that holds the music fixture, its names written without quotes
//! (`scripts/test-dbs.sh up` starts the server in a local container
//! and loads `QT_MUSIC_CAPS` so), and run with
//! `cargo test -p quarb-oracle -- --ignored`. Needs an Oracle
//! Instant Client on the loader path (libclntsh).
//!
//! Verified against Oracle Free, release 23.26.
//!
//! A name the server stores with no lowercase letter is listed in
//! lower case (spec: Names Across Domains; the user's rulings of
//! 2026-12-19, L45 and L46), so the queries are the ones every other
//! database is asked.

use quarb_oracle::{OracleAdapter, PlanDoor};

fn target() -> String {
    std::env::var("QUARB_ORACLE_CAPS").expect("QUARB_ORACLE_CAPS connection string")
}

fn adapter() -> OracleAdapter {
    OracleAdapter::connect(&target()).unwrap()
}

fn values(query: &str) -> Vec<String> {
    let a = adapter();
    match quarb::run(query, &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    }
}

fn nodes(query: &str) -> Vec<String> {
    let a = adapter();
    match quarb::run(query, &a).unwrap() {
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.locator(n)).collect(),
        quarb::QueryResult::Values(_) => panic!("expected nodes"),
    }
}

#[test]
#[ignore = "needs QUARB_ORACLE_CAPS pointing at an ordinary music schema"]
fn an_ordinary_schema_is_listed_in_lower_case() {
    assert_eq!(
        nodes("/*"),
        ["/albums", "/artists", "/invoices", "/sessions", "/tracks"]
    );
    assert_eq!(values("/tracks/1::title"), ["Mars"]);
    assert_eq!(
        values("/tracks/*[::price < 1]::title @| sort"),
        ["Bourree", "Gymnopedie No.1", "Venus"]
    );
    // the stored capitals are no name of the arbor
    assert!(nodes("/TRACKS/*").is_empty());
}

#[test]
#[ignore = "needs QUARB_ORACLE_CAPS pointing at an ordinary music schema"]
fn fk_machinery() {
    // the two-step join as a path, over USER_CONSTRAINTS FKs: a
    // reference's column and its target are listed as the tables are
    assert_eq!(
        values("/tracks/1::album_id-->::artist_id-->::name"),
        ["Holst"]
    );
}

/// The plan's door: the catalog under the arbor's names, for the
/// names a statement finds when it writes them bare, and the
/// statement over the same connection.
#[test]
#[ignore = "needs QUARB_ORACLE_CAPS pointing at an ordinary music schema"]
fn the_plans_door_holds_the_catalog_and_runs_the_statement() {
    let door = PlanDoor::connect(&target()).unwrap();
    let facts = door.column_catalog(&["albums"]).unwrap();
    let names: Vec<&str> = facts.iter().map(|f| f.0.as_str()).collect();
    assert_eq!(names, ["id", "title", "year", "artist_id"]);
    // numeric: the key, the year and the reference
    let numeric: Vec<bool> = facts.iter().map(|f| f.1).collect();
    assert_eq!(numeric, [true, false, true, true]);
    // none is declared JSON, and the title's text compares exactly
    assert!(facts.iter().all(|f| !f.2), "{facts:?}");
    assert!(facts[1].3, "{facts:?}");
    // the stored spelling is no name of the arbor, nor is a table
    // that is not there
    assert!(door.column_catalog(&["ALBUMS"]).unwrap().is_empty());
    assert!(door.column_catalog(&["nosuch"]).unwrap().is_empty());
    // every name of the schema was written without quotes
    assert!(
        door.not_written_bare(&["albums"], &["title".to_string()])
            .unwrap()
            .is_empty()
    );
    // a plan writes the listed name bare, which the server reads
    // back in capitals
    let (cols, rows) = door
        .raw_query("SELECT albums.title FROM albums", Some("albums"), None)
        .unwrap();
    // (the server's label is the stored name, in capitals: a column
    // of the FROM table answers under the name the arbor lists, the
    // one read alone and every column of the table alike)
    assert_eq!(cols, ["title"]);
    let (cols, _) = door
        .raw_query("SELECT * FROM albums", Some("albums"), None)
        .unwrap();
    assert_eq!(cols, ["id", "title", "year", "artist_id"]);
    let titles: Vec<String> = rows.iter().map(|r| r[0].to_string()).collect();
    assert_eq!(
        titles,
        ["The Planets", "Mikrokosmos", "Gymnopedies", "Quartets"]
    );
}

/// What a column refers to, for a plan that follows the reference in
/// its statement: the far table and its key, by the catalog's one
/// declared key.
#[test]
#[ignore = "needs QUARB_ORACLE_CAPS pointing at a music database"]
fn the_door_names_what_a_column_refers_to() {
    let config = std::env::var("QUARB_ORACLE_CAPS").expect("QUARB_ORACLE_CAPS");
    let door = PlanDoor::connect(&config).unwrap();
    let target = |table: &str, column: &str| door.reference_target(table, column).unwrap();
    let to = |table: &str, key: &str| Some((table.to_string(), key.to_string()));
    assert_eq!(target("tracks", "album_id"), to("albums", "id"));
    assert_eq!(target("albums", "artist_id"), to("artists", "id"));
    assert_eq!(target("invoices", "track_id"), to("tracks", "id"));
    assert_eq!(target("tracks", "title"), None);
    assert_eq!(target("tracks", "nosuch"), None);
    assert_eq!(target("nosuch", "album_id"), None);
}
