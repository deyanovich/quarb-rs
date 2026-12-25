//! End-to-end: a flat posts table, no views, no schema graph — the
//! bipartite closure conjured entirely by a model file.

use quarb::ArborAdapter as _;
use quarb_model::{ModelAdapter, parse_model};
use quarb_sqlite::SqliteAdapter;
use rusqlite::Connection;

fn forum() -> ModelAdapter<SqliteAdapter> {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE posts (id INTEGER PRIMARY KEY, ip TEXT, cookie TEXT);
        INSERT INTO posts VALUES
          (1,'ip-a','ck-1'), (2,'ip-a','ck-2'), (3,'ip-b','ck-2'),
          (4,'ip-b','ck-3'), (5,'ip-c','ck-9'),
          (6,'ip-a','ck-1');           -- a parallel edge (ck-1,ip-a)
        "#,
    )
    .unwrap();
    let base = SqliteAdapter::load(&conn).unwrap();
    let model = parse_model(
        r#"
        node /ips/ip:         /posts/*::ip    @| unique;
        node /cookies/cookie: /posts/*::cookie @| unique;
        ref /posts/*::ip     --> ips;
        ref /posts/*::cookie --> cookies;
        edge /posts/*: ::cookie -- ::ip;
        "#,
    )
    .unwrap();
    ModelAdapter::new(base, model)
}

fn values(a: &ModelAdapter<SqliteAdapter>, q: &str) -> Vec<String> {
    match quarb::run(q, a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(ns) => ns
            .into_iter()
            .map(|n| a.name(n).unwrap_or_default())
            .collect(),
    }
}

#[test]
fn derived_containers_are_root_siblings() {
    let a = forum();
    let mut roots = values(&a, "/*");
    roots.sort();
    assert_eq!(roots, vec!["cookies", "ips", "posts"]);
    // string-keyed distinct: 4 cookies, 3 ips
    assert_eq!(values(&a, "/cookies/* @| count"), vec!["4"]);
    assert_eq!(values(&a, "/ips/* @| count"), vec!["3"]);
    // Children answer to their role, never to their value: the
    // value is reached by projection or predicate.
    assert_eq!(values(&a, "/cookies/cookie @| count"), vec!["4"]);
    assert_eq!(values(&a, "/cookies/ck-2 @| count"), vec!["0"]);
    assert_eq!(values(&a, "/cookies/cookie[:: = 'ck-2']::"), vec!["ck-2"]);
    // an elevated node has no named properties: its one datum lives
    // on the bare projection, so a column name answers nothing
    assert_eq!(values(&a, "/cookies/cookie[:: = 'ck-2']::cookie"), vec![""]);
}

#[test]
fn declared_refs_resolve_and_backlink() {
    let a = forum();
    // a base row resolves its ip into the container
    assert_eq!(values(&a, "/posts/1::ip-->::"), vec!["ip-a"]);
    // Forward, the step is named for the role it lands on.
    assert_eq!(values(&a, "/posts/1--ip::"), vec!["ip-a"]);
    // Backward it lands on a row, so it is named for the row.
    // `--cookie` from a cookie node names no relation at all: it
    // would have to land on something that is not a cookie.
    assert_eq!(
        values(&a, "/cookies/cookie[:: = 'ck-2']--posts::id"),
        vec!["2", "3"]
    );
    assert_eq!(
        values(&a, "/cookies/cookie[:: = 'ck-2']--cookie @| count"),
        vec!["0"]
    );
}

#[test]
fn pair_edges_close_the_walk() {
    let a = forum();
    // the payoff: every step names the role it lands on, and the
    // junction is never spelled twice. ck-1..ck-3 chain over
    // ip-a/ip-b.
    let mut got = values(&a, "/cookies/cookie[:: = 'ck-1'](--ip--cookie)+::");
    got.sort();
    assert_eq!(got, vec!["ck-2", "ck-3"]);
    // ck-9 shares no ip: alone
    assert_eq!(
        values(&a, "/cookies/cookie[:: = 'ck-9'](--ip--cookie)+:: @| count"),
        vec!["0"]
    );
    // an edge-declared row is its own edge: posts 1 and 6 are two
    // edges from ck-1 to ip-a, each naming its row; the node set
    // behind them is one neighbour (spec: Model Files, edge rows)
    assert_eq!(
        values(&a, "/cookies/cookie[:: = 'ck-1']--ip @| count"),
        vec!["2"]
    );
    let mut rows = values(&a, "/cookies/cookie[:: = 'ck-1']--ip | $-::id");
    rows.sort();
    assert_eq!(rows, vec!["1", "6"]);
    assert_eq!(
        values(&a, "/cookies/cookie[:: = 'ck-1']--ip @| collapse @| count"),
        vec!["1"]
    );
}

#[test]
fn derived_nodes_carry_container_traits() {
    let a = forum();
    assert_eq!(values(&a, "/ips/*<ip> @| count"), vec!["3"]);
    assert_eq!(
        values(&a, "/cookies/cookie<cookie>[:: = 'ck-1']::"),
        vec!["ck-1"]
    );
}

#[test]
fn elevated_nodes_answer_the_rows_their_values_were_read_from() {
    let a = forum();
    // An elevated value was made from the rows that hold it, and its
    // provenance is theirs, an entry for each with the column read
    // there: `ck-1` stands in the posts 1 and 6. The keys that read
    // one component read the first entry's. (Until 0.80 the node
    // answered a derivation, the word `model` and its container, and
    // nothing of any row.)
    let ck1 = "/cookies/cookie[:: = 'ck-1']";
    let read = |key: &str| values(&a, &format!("{ck1}{key}"));
    assert_eq!(
        [
            read(" | :@provenance | :path"),
            read(" | :@provenance | :field"),
            read(":path"),
            read(":instant"),
        ],
        [
            vec!["/posts/1, /posts/6"],
            vec!["cookie, cookie"],
            vec!["/posts/1"],
            vec![""]
        ]
    );
    // The container is the model's own: it was read from no source
    // and answers an empty provenance, its place no path of any data
    // (it answered `/cookies` here until that was ruled).
    assert_eq!(values(&a, "/cookies:path"), vec![""]);
    assert_eq!(values(&a, "/cookies:source"), vec![""]);
    // Base rows forward to the base adapter (which records none).
    assert_eq!(values(&a, "/posts/1:source"), vec![""]);
}

#[test]
fn reverse_resolve_scans_past_derived_nodes() {
    let a = forum();
    // `<--(::prop)` scans every node in the arbor asking "does your
    // prop resolve to me?" — derived nodes (class containers,
    // elevated values) must answer no rather than hand their tagged
    // ids to the base adapter. Anchored on an elevated value the
    // scan finds the rows whose ref resolves there.
    assert_eq!(
        values(&a, "/ips/ip[:: = 'ip-b']<--(::ip)::id"),
        vec!["3", "4"]
    );
    // And a query anchored on a base node completes without panicking.
    assert_eq!(values(&a, "/posts/1<--(::ip) @| count"), vec!["0"]);
}

/// Aliased rows of a table share a name, which is no identity: a
/// constructor over them keeps every row.
#[test]
fn aliased_rows_keep_their_count() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE cast (mention TEXT, name TEXT);
         INSERT INTO cast VALUES ('Tom','Tom Sawyer'),('Huck','Huckleberry Finn'),('Becky','Becky Thatcher');",
    )
    .unwrap();
    let base = SqliteAdapter::load(&conn).unwrap();
    let model =
        parse_model("node /characters/character: /cast/*;\nnode /characters/character: /cast/*;")
            .unwrap();
    let a = ModelAdapter::new(base, model);
    assert_eq!(values(&a, "/characters/character @| count"), vec!["3"]);
    assert_eq!(
        values(&a, "/characters/character[::mention = 'Huck']::name"),
        vec!["Huckleberry Finn"]
    );
}
