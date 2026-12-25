//! Live integration tests, gated on a running server: set
//! `QUARB_MSSQL` to a connection string for a database loaded
//! with the music fixture (`scripts/test-dbs.sh up` starts the
//! server in a local container and loads `scripts/test-dbs/music.sql`
//! through `translate.py`) and run with
//! `cargo test -p quarb-mssql -- --ignored`.
//!
//! Verified against SQL Server 2022.

use quarb_mssql::MssqlAdapter;

fn adapter() -> MssqlAdapter {
    let target = std::env::var("QUARB_MSSQL").expect("QUARB_MSSQL connection string");
    MssqlAdapter::connect(&target).unwrap()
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
#[ignore = "needs QUARB_MSSQL pointing at a music database"]
fn catalog_and_rows() {
    assert_eq!(
        nodes("/*"),
        ["/albums", "/artists", "/invoices", "/sessions", "/tracks"]
    );
    assert_eq!(values("/tracks/1::title"), ["Mars"]);
    assert_eq!(
        values("/tracks/*[::price < 1]::title @| sort"),
        ["Bourree", "Gymnopedie No.1", "Venus"]
    );
}

#[test]
#[ignore = "needs QUARB_MSSQL pointing at a music database"]
fn fk_machinery() {
    // the two-step join as a path, over sys.foreign_key_columns
    assert_eq!(
        values("/tracks/1::album_id-->::artist_id-->::name"),
        ["Holst"]
    );
}

/// The plan's door: the catalog of a table under the query's own
/// spelling, and the statement over the same connection. The server
/// finds a name by the database's collation, without regard to case
/// by default, where the scan finds what the arbor lists: another
/// case is another name here.
#[test]
#[ignore = "needs QUARB_MSSQL pointing at a music database"]
fn the_plans_door_holds_the_catalog_and_runs_the_statement() {
    let target = std::env::var("QUARB_MSSQL").expect("QUARB_MSSQL connection string");
    let door = quarb_mssql::PlanDoor::connect(&target).unwrap();
    let facts = door.column_catalog(&["albums"]).unwrap();
    let names: Vec<&str> = facts.iter().map(|f| f.0.as_str()).collect();
    assert_eq!(names, ["id", "title", "year", "artist_id"]);
    // numeric: the key, the year and the reference
    let numeric: Vec<bool> = facts.iter().map(|f| f.1).collect();
    assert_eq!(numeric, [true, false, true, true]);
    // none is declared json, and none compares its text exactly
    assert!(facts.iter().all(|f| !f.2 && !f.3), "{facts:?}");
    assert!(door.column_catalog(&["Albums"]).unwrap().is_empty());
    assert!(door.column_catalog(&["nosuch"]).unwrap().is_empty());
    let (cols, rows) = door
        .raw_query("SELECT albums.title FROM albums", Some("albums"), None)
        .unwrap();
    assert_eq!(cols, ["title"]);
    let titles: Vec<String> = rows.iter().map(|r| r[0].to_string()).collect();
    assert_eq!(
        titles,
        ["The Planets", "Mikrokosmos", "Gymnopedies", "Quartets"]
    );
    // a join's uniqueness is not held by this driver: declined
    assert!(
        door.raw_query("SELECT 1", None, Some(("albums", &["id".to_string()][..])))
            .is_err()
    );
}

/// The key the rows of a `top` are fetched by: the table's one key
/// column, where the scan reads the command's column as a number.
#[test]
#[ignore = "needs QUARB_MSSQL pointing at a music database"]
fn the_rows_of_a_top_are_fetched_by_the_key() {
    let target = std::env::var("QUARB_MSSQL").expect("QUARB_MSSQL connection string");
    let door = quarb_mssql::PlanDoor::connect(&target).unwrap();
    let key = |table: &str, column: &str| door.top_rows_key(table, Some(column)).unwrap();
    assert_eq!(key("tracks", "secs"), Some(("[id]".to_string(), None)));
    assert_eq!(key("tracks", "price"), Some(("[id]".to_string(), None)));
    assert_eq!(key("tracks", "title"), None);
    assert_eq!(key("tracks", "nosuch"), None);
    assert_eq!(key("nosuch", "secs"), None);
    // for a cut of the first rows: the key alone
    assert_eq!(
        door.top_rows_key("tracks", None).unwrap(),
        Some(("[id]".to_string(), None))
    );
}

/// What a column refers to, for a plan that follows the reference in
/// its statement: the far table and its key, by the catalog's one
/// declared key.
#[test]
#[ignore = "needs QUARB_MSSQL pointing at a music database"]
fn the_door_names_what_a_column_refers_to() {
    let config = std::env::var("QUARB_MSSQL").expect("QUARB_MSSQL");
    let door = quarb_mssql::PlanDoor::connect(&config).unwrap();
    let target = |table: &str, column: &str| door.reference_target(table, column).unwrap();
    let to = |table: &str, key: &str| Some((table.to_string(), key.to_string()));
    assert_eq!(target("tracks", "album_id"), to("albums", "id"));
    assert_eq!(target("albums", "artist_id"), to("artists", "id"));
    assert_eq!(target("invoices", "track_id"), to("tracks", "id"));
    assert_eq!(target("tracks", "title"), None);
    assert_eq!(target("tracks", "nosuch"), None);
    assert_eq!(target("nosuch", "album_id"), None);
}
