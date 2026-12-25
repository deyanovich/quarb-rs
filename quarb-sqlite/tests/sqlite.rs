//! End-to-end tests: queries run through the engine against a
//! materialized SQLite database. The schema's declared foreign keys
//! drive `~>` resolution, `->`/`<-` crosslinks, and `<~` reverse
//! resolution.

use quarb::ArborAdapter as _;
use quarb_sqlite::SqliteAdapter;
use rusqlite::Connection;

/// The order a plan owes, as its driver takes it.
fn order_of(plan: &quarb_sql::Pushdown) -> quarb_relational::PlanOrder<'_> {
    quarb_relational::PlanOrder {
        table: plan.order_table.as_deref(),
        then: plan.order_then.as_deref(),
        then_as: plan.order_then_as.as_deref(),
        first: plan.order_first.as_deref(),
        desc: plan.order_desc,
        groups: plan.order_groups,
        limit: plan.limit,
    }
}

fn adapter() -> SqliteAdapter {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE artists (
          id INTEGER PRIMARY KEY,
          name TEXT
        );
        CREATE TABLE albums (
          id INTEGER PRIMARY KEY,
          title TEXT,
          artist_id INTEGER REFERENCES artists(id)
        );
        CREATE TABLE tracks (
          id INTEGER PRIMARY KEY,
          title TEXT,
          album_id INTEGER REFERENCES albums(id),
          price REAL,
          secs INTEGER
        );
        INSERT INTO artists VALUES (1, 'Holst'), (2, 'Bartok'), (3, 'Satie');
        INSERT INTO albums VALUES
          (1, 'The Planets', 1),
          (2, 'Mikrokosmos', 2),
          (3, 'Gymnopedies', 3),
          (4, 'Quartets', 2);
        INSERT INTO tracks VALUES
          (1, 'Mars', 1, 1.29, 430),
          (2, 'Venus', 1, 0.99, 480),
          (3, 'Jupiter', 1, 1.29, 470),
          (4, 'Bourree', 2, 0.99, 95),
          (5, 'Ostinato', 2, 1.29, 140),
          (6, 'Gymnopedie No.1', 3, 0.99, 210),
          (7, 'Quartet No.4', 4, 1.29, 1500),
          (8, 'Unfiled Sketch', NULL, 0.50, 60);
        "#,
    )
    .unwrap();
    SqliteAdapter::load(&conn).unwrap()
}

/// A cell's kind is `cell` (spec: Traits), then its column's
/// declared type as a trait, lowercased and stripped of parameters,
/// and the derived kind beside it (spec: adapter traits); tables and
/// rows carry their kinds alone.
#[test]
fn cells_carry_their_columns_type_traits() {
    assert_eq!(values("/tracks/1/price:traits"), ["cell, real, number"]);
    assert_eq!(values("/tracks/1/title:traits"), ["cell, text, string"]);
    assert_eq!(values("/tracks/1/secs:traits"), ["cell, integer, number"]);
    assert_eq!(values("/tracks/1/secs:kind"), ["cell"]);
    assert_eq!(values("/tracks/1:kind"), ["row"]);
    assert_eq!(values("/tracks:kind"), ["table"]);
    assert_eq!(values("/tracks/1/*<number> @| count"), ["4"]);
    assert_eq!(
        values("/tracks/1/*<integer>:name @| join(\", \")"),
        ["id, album_id, secs"]
    );
    assert_eq!(
        values("/tracks/*/*<string> @| count"),
        values("/tracks/* @| count")
    );
    assert_eq!(values("/tracks:traits"), ["table"]);
    assert_eq!(values("/tracks/1:traits"), ["row"]);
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
        quarb::QueryResult::Nodes(ns) => ns.into_iter().map(|n| a.locator(n)).collect(),
        quarb::QueryResult::Values(_) => panic!("expected nodes"),
    }
}

#[test]
fn tables_and_rows() {
    // tables are the root's children; rows are named by primary key
    assert_eq!(nodes("/*"), vec!["/albums", "/artists", "/tracks"]);
    assert_eq!(values("/tracks:::n-rows"), vec!["8"]);
    assert_eq!(nodes("/tracks/7"), vec!["/tracks/7"]);
    assert_eq!(values("/artists/2::name"), vec!["Bartok"]);
    // columns are properties; SQL NULL is null (dropna filters)
    assert_eq!(values("/tracks/*[::price > 1]::title @| count"), vec!["4"]);
    assert_eq!(values("/tracks/*[::album_id] @| count"), vec!["7"]);
    assert_eq!(values("/tracks/8:::table"), vec!["tracks"]);
}

#[test]
fn fk_resolution() {
    // ~> follows a declared foreign key: no join spelled
    assert_eq!(values("/tracks/1::album_id-->::title"), vec!["The Planets"]);
    // ... and chains: track -> album -> artist
    assert_eq!(
        values("/tracks/*[::title = \"Bourree\"]::album_id-->::artist_id-->::name"),
        vec!["Bartok"]
    );
    // a NULL FK resolves to nothing, not an error
    assert_eq!(values("/tracks/8::album_id-->::title @| count"), vec!["0"]);
    // the hint names a table for undeclared references
    assert_eq!(
        values("/tracks/1::album_id-->albums::title"),
        vec!["The Planets"]
    );
}

#[test]
fn fk_links() {
    // each FK column is an outgoing crosslink labeled by column name
    assert_eq!(nodes("/tracks/4->album"), vec!["/albums/2"]);
    assert_eq!(nodes("/tracks/4->album->artist"), vec!["/artists/2"]);
    // backlinks: which rows point here?
    assert_eq!(
        nodes("/albums/1<-album"),
        vec!["/tracks/1", "/tracks/2", "/tracks/3"]
    );
    // reverse resolution: rows whose artist_id points here
    assert_eq!(
        values("/artists/2<--(::artist_id)::title"),
        vec!["Mikrokosmos", "Quartets"]
    );
    // scoped, by name and through any property: a row's columns are
    // its properties, and only the declared key resolves on its own
    // (album 2's id equals the artist's key and must not count).
    assert_eq!(
        values("/artists/2<--(/albums/*::artist_id)::title"),
        vec!["Mikrokosmos", "Quartets"]
    );
    assert_eq!(
        values("/artists/2<--(/albums/*::*)::title"),
        vec!["Mikrokosmos", "Quartets"]
    );
    // decided by declaration, whatever the scope's predicates let
    // through: albums declare a key into artists, so an empty answer
    // is a true empty…
    assert!(values("/artists/2<--(/albums/*[::id > 99]::*)::title").is_empty());
    // …and tracks declare a key into albums only: nothing declared
    // on them can refer to an artist, and the query is refused.
    let a = adapter();
    let err = quarb::run("/artists/2<--(/tracks/*::*)", &a).unwrap_err();
    assert!(err.to_string().contains("nothing declared"), "{err}");
    // a written reference label takes the responsibility
    assert!(quarb::run("/artists/2<--artists(/tracks/*::*)", &a).is_ok());
}

#[test]
fn sql_shapes() {
    // SELECT title, price FROM tracks WHERE price < 1 ORDER BY title
    assert_eq!(
        values("/tracks/*[::price < 1] @| sort_by(::title) | %(::title; ::price)"),
        vec![
            "%(title = \"Bourree\"; price = 0.99)",
            "%(title = \"Gymnopedie No.1\"; price = 0.99)",
            "%(title = \"Unfiled Sketch\"; price = 0.5)",
            "%(title = \"Venus\"; price = 0.99)"
        ]
    );
    // GROUP BY album HAVING count > 1 — via the FK chain in the key
    assert_eq!(
        values(
            "/tracks/*[::album_id] | .album(::album_id-->::title) @|{.album} \
             count | .n | [$_ > 1] | %."
        ),
        vec![
            "%(album = \"The Planets\"; n = 3)",
            "%(album = \"Mikrokosmos\"; n = 2)"
        ]
    );
    // JOIN with projection of both sides (the witness)
    assert_eq!(
        values(
            "/tracks/*[::secs > 400] <=> /albums/*[::id = $$0::album_id] \
             | %(album = $$1::title; ::title)"
        ),
        vec![
            "%(album = \"The Planets\"; title = \"Mars\")",
            "%(album = \"The Planets\"; title = \"Venus\")",
            "%(album = \"The Planets\"; title = \"Jupiter\")",
            "%(album = \"Quartets\"; title = \"Quartet No.4\")"
        ]
    );
    // correlated subquery: albums with revenue over 2 (SUM per row)
    assert_eq!(
        values(
            "/albums/* | .id(::id) \
             | .rev(^/tracks/*[::album_id = $.id]::price @| sum) \
             | [$.rev > 2] | %(::title; revenue = $.rev)"
        ),
        vec![
            "%(title = \"The Planets\"; revenue = 3.5700000000000003)",
            "%(title = \"Mikrokosmos\"; revenue = 2.2800000000000002)"
        ]
    );
}

/// Reserved-word / special-character table names must be quoted, and
/// WITHOUT ROWID tables (which have no rowid column) must still load.
/// Before the fix, `specs()`/`fetch_rows_where` interpolated the name
/// unquoted and unconditionally selected `rowid`, so these tables
/// failed to load (silently empty under the lazy model).
#[test]
fn tricky_names_and_without_rowid() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE "Order" (id INTEGER PRIMARY KEY, note TEXT);
        CREATE TABLE "my table" (id INTEGER PRIMARY KEY, note TEXT);
        CREATE TABLE kv (k TEXT PRIMARY KEY, v TEXT) WITHOUT ROWID;
        INSERT INTO "Order" VALUES (1, 'a'), (2, 'b');
        INSERT INTO "my table" VALUES (1, 'x');
        INSERT INTO kv VALUES ('one', '1'), ('two', '2'), ('three', '3');
        "#,
    )
    .unwrap();
    // Pre-fix this errored (the eager path propagates the failure).
    let a = SqliteAdapter::load(&conn).unwrap();

    let node = |table: &str| {
        a.children(a.root())
            .into_iter()
            .find(|n| a.name(*n).as_deref() == Some(table))
            .unwrap_or_else(|| panic!("table {table} missing"))
    };
    assert_eq!(a.children(node("Order")).len(), 2);
    assert_eq!(a.children(node("my table")).len(), 1);
    // WITHOUT ROWID: rows load, keyed by the single-column pk (`k`),
    // ordered by that key (ordinals stand in for the absent rowid).
    let kv_keys: Vec<String> = a
        .children(node("kv"))
        .iter()
        .filter_map(|n| a.name(*n))
        .collect();
    assert_eq!(kv_keys, vec!["one", "three", "two"]);
}

/// Pushdown may only ever change speed: the pushed path and the
/// scan path must produce identical output.
#[test]
fn pushdown_matches_scan() {
    use std::io::Write as _;
    // A file-backed DB (raw_query opens by path).
    let dir = std::env::temp_dir().join("quarb-sqlite-pushdown-test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("music.db");
    let _ = std::fs::remove_file(&path);
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE tracks (id INTEGER PRIMARY KEY, title TEXT, secs INTEGER, price REAL);
             INSERT INTO tracks VALUES (1,'Mars',430,1.29), (2,'Venus',480,0.99),
               (3,'Jupiter',470,1.29), (4,'Bourree',95,0.99);",
        )
        .unwrap();
        std::io::stdout().flush().unwrap();
    }
    let cases = [
        "/tracks/* @| count",
        "/tracks/* | ::price @| sum",
        "/tracks/*[::price < 1] | %(::title; ::secs)",
        "/tracks/*[::secs > 100 && ::price >= 1] | ::title",
    ];
    for q in cases {
        let plan = quarb_sql::pushdown(q, Some(quarb_sql::Dialect::Sqlite))
            .unwrap_or_else(|| panic!("expected pushdown for {q}"));
        let (cols, rows) = quarb_sqlite::raw_query(
            &path,
            &plan.sql,
            &order_of(&plan),
            plan.join_left
                .as_ref()
                .map(|(t, c)| (t.as_str(), c.as_slice())),
        )
        .unwrap();
        let pushed: Vec<String> = rows
            .into_iter()
            .map(|row| {
                if cols.len() <= 1 {
                    row[0].to_string()
                } else {
                    quarb::Value::Record(cols.iter().cloned().zip(row).collect()).to_string()
                }
            })
            .collect();
        let adapter = SqliteAdapter::open(&path).unwrap();
        let scanned: Vec<String> = match quarb::run(q, &adapter).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
            quarb::QueryResult::Nodes(_) => panic!("expected values for {q}"),
        };
        assert_eq!(pushed, scanned, "pushdown/scan divergence for: {q}");
    }
}

/// Partial pushdown identity: the filtered-fetch adapter running
/// the ORIGINAL query equals the plain scan.
#[test]
fn filtered_open_matches_scan() {
    let dir = std::env::temp_dir().join("quarb-sqlite-partial-test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("events.db");
    let _ = std::fs::remove_file(&path);
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE events (id INTEGER PRIMARY KEY, kind TEXT, amount REAL);
             INSERT INTO events VALUES
               (1,'a',10.0),(2,'b',20.0),(3,'a',30.0),(4,'b',40.0),(5,'a',50.0);",
        )
        .unwrap();
    }
    let q = "/events/*[::kind = \"a\"] | ::amount | .half(::amount idiv 25) @|{.half} \
             count | .n | %.";
    let plan =
        quarb_sql::partial_pushdown(q, Some(quarb_sql::Dialect::Sqlite)).expect("partial plan");
    let run = |a: &SqliteAdapter| -> Vec<String> {
        match quarb::run(q, a).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
            _ => panic!("expected values"),
        }
    };
    let filtered = SqliteAdapter::open_filtered(&path, &plan.table, &plan.where_sql).unwrap();
    let plain = SqliteAdapter::open(&path).unwrap();
    assert_eq!(run(&filtered), run(&plain));
}

/// An every-witness plan (`<=>*`) runs without the uniqueness gate
/// and answers the rows of one driver in the joined table's own
/// order, after the driver's: what the engine's own evaluation
/// answers.
#[test]
fn raw_query_orders_an_every_witness_join_by_both_keys() {
    let path = std::env::temp_dir().join(format!(
        "quarb-sqlite-every-witness-{}.db",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let conn = Connection::open(&path).unwrap();
    // the readings are stored out of their sensors' order
    conn.execute_batch(
        r#"
        CREATE TABLE owners (id INTEGER PRIMARY KEY, sensor TEXT UNIQUE, team TEXT);
        CREATE TABLE readings (id INTEGER PRIMARY KEY, sensor TEXT, val REAL);
        INSERT INTO owners VALUES (1, 'a', 'core'), (2, 'b', 'edge'), (3, 'c', 'lab');
        INSERT INTO readings VALUES (1, 'b', 7.5), (2, 'a', 5.0), (3, 'b', 3.0), (4, 'a', 1.5);
        "#,
    )
    .unwrap();
    drop(conn);
    let q = "/owners/* <=>* /readings/*[::sensor = $$0::sensor] | %(team = ::team; val = $$1::val)";
    let plan = quarb_sql::pushdown(q, Some(quarb_sql::Dialect::Sqlite)).expect("pushes");
    let (_, rows) = quarb_sqlite::raw_query(
        &path,
        &plan.sql,
        &order_of(&plan),
        plan.join_left
            .as_ref()
            .map(|(t, c)| (t.as_str(), c.as_slice())),
    )
    .expect("an every-witness join runs without a unique key");
    let pushed: Vec<String> = rows
        .iter()
        .map(|r| {
            r.iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    assert_eq!(pushed, ["core 5.0", "core 1.5", "edge 7.5", "edge 3.0"]);
    // the engine's own evaluation, the same rows in the same order
    let adapter = SqliteAdapter::open(&path).unwrap();
    let scanned: Vec<String> = match quarb::run(q, &adapter).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        scanned,
        [
            r#"%(team = "core"; val = 5.0)"#,
            r#"%(team = "core"; val = 1.5)"#,
            r#"%(team = "edge"; val = 7.5)"#,
            r#"%(team = "edge"; val = 3.0)"#
        ]
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn raw_query_join_uniqueness_gate() {
    // The witness-JOIN soundness gate: a plan whose ON binds the
    // left table by its primary key executes; one bound by a
    // non-key column is refused (the SQL JOIN would multiply rows
    // where the engine's existential binding does not).
    let path = std::env::temp_dir().join(format!(
        "quarb-sqlite-unique-gate-{}.db",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE a (id INTEGER PRIMARY KEY, name TEXT);
        CREATE TABLE b (id INTEGER PRIMARY KEY, a_id INTEGER REFERENCES a(id));
        INSERT INTO a VALUES (1, 'one'), (2, 'two');
        INSERT INTO b VALUES (10, 1), (11, 1), (12, 2);
        "#,
    )
    .unwrap();
    drop(conn);

    let sql = "SELECT a.name, b.id FROM a JOIN b ON b.a_id = a.id";
    let ok = quarb_sqlite::raw_query(
        &path,
        sql,
        &quarb_relational::PlanOrder {
            table: Some("b"),
            ..Default::default()
        },
        Some(("a", &["id".to_string()][..])),
    );
    assert_eq!(ok.expect("PK-bound join executes").1.len(), 3);

    let refused = quarb_sqlite::raw_query(
        &path,
        "SELECT b.id FROM b JOIN a ON a.a_id = b.a_id",
        &quarb_relational::PlanOrder {
            table: Some("a"),
            ..Default::default()
        },
        Some(("b", &["a_id".to_string()][..])),
    );
    assert!(
        refused.is_err(),
        "non-key binding must refuse: the JOIN multiplies rows"
    );

    let _ = std::fs::remove_file(&path);
}

/// The gate asks the test every relational driver shares (the review
/// of 2026-11-23): a key's column bound under another case binds it,
/// as on PostgreSQL, MySQL and DuckDB, and a unique index over an
/// expression is no key and no error (its column has no name, and
/// the read of it failed the whole plan).
#[test]
fn the_uniqueness_gate_is_the_shared_one() {
    let path = std::env::temp_dir().join(format!(
        "quarb-sqlite-unique-shared-{}.db",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE a (id INTEGER PRIMARY KEY, name TEXT, code TEXT);
        CREATE UNIQUE INDEX a_lower ON a (lower(name));
        CREATE UNIQUE INDEX a_code ON a (code);
        CREATE TABLE b (id INTEGER PRIMARY KEY, a_code TEXT, a_name TEXT);
        INSERT INTO a VALUES (1, 'one', 'x'), (2, 'two', 'y');
        INSERT INTO b VALUES (10, 'x', 'one'), (11, 'x', 'one'), (12, 'y', 'two');
        "#,
    )
    .unwrap();
    drop(conn);
    let order = quarb_relational::PlanOrder {
        table: Some("b"),
        ..Default::default()
    };
    // the unique index's column, named in another case
    let bound = quarb_sqlite::raw_query(
        &path,
        "SELECT a.name, b.id FROM b JOIN a ON a.code = b.a_code",
        &order,
        Some(("a", &["CODE".to_string()][..])),
    );
    assert_eq!(bound.expect("a unique index binds the join").1.len(), 3);
    // a column that only an expression index covers is no key: the
    // join is refused by the gate's own words
    let refused = quarb_sqlite::raw_query(
        &path,
        "SELECT a.id, b.id FROM b JOIN a ON a.name = b.a_name",
        &order,
        Some(("a", &["name".to_string()][..])),
    );
    let e = refused
        .expect_err("an expression index is no key")
        .to_string();
    assert!(e.contains("does not bind a by a unique key"), "{e}");
    let _ = std::fs::remove_file(&path);
}

/// A database that never touched a filesystem: serialize the test
/// db to bytes, reopen with from_bytes (the browser-upload path),
/// and query — FK resolution included.
#[test]
fn from_bytes_roundtrip() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE artists (id INTEGER PRIMARY KEY, name TEXT);
         CREATE TABLE tracks (id INTEGER PRIMARY KEY, title TEXT,
                              artist_id INTEGER REFERENCES artists(id));
         INSERT INTO artists VALUES (1, 'Holst');
         INSERT INTO tracks VALUES (1, 'Jupiter', 1), (2, 'Mars', 1);",
    )
    .unwrap();
    let bytes: Vec<u8> = conn.serialize(rusqlite::MAIN_DB).unwrap().to_vec();
    drop(conn);
    let a = SqliteAdapter::from_bytes(&bytes).unwrap();
    let got = match quarb::run("/tracks/*[::artist_id-->::name = \"Holst\"]::title", &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        _ => panic!("expected values"),
    };
    assert_eq!(got, vec!["Jupiter", "Mars"]);
}

/// The declared-references fixture: one flat table whose two TEXT
/// columns are identities, plus the SELECT DISTINCT dimension views
/// over them — the ad-hoc bipartite graph a schema without foreign
/// keys only implies.
fn forum() -> SqliteAdapter {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE posts (
          id INTEGER PRIMARY KEY,
          ip TEXT NOT NULL,
          cookie TEXT NOT NULL
        );
        INSERT INTO posts VALUES
          (1, 'ip-a', 'ck-1'),
          (2, 'ip-a', 'ck-2'),
          (3, 'ip-b', 'ck-2'),
          (4, 'ip-b', 'ck-3'),
          (5, 'ip-c', 'ck-9');
        CREATE VIEW cookies AS SELECT DISTINCT cookie AS id FROM posts;
        CREATE VIEW ips     AS SELECT DISTINCT ip     AS id FROM posts;
        "#,
    )
    .unwrap();
    let refs = [
        ("cookie".to_string(), "cookies".to_string()),
        ("ip".to_string(), "ips".to_string()),
    ];
    SqliteAdapter::load_with_refs(&conn, &refs).unwrap()
}

fn forum_nodes(query: &str) -> Vec<String> {
    let a = forum();
    match quarb::run(query, &a).unwrap() {
        quarb::QueryResult::Nodes(ns) => ns.into_iter().map(|n| a.locator(n)).collect(),
        quarb::QueryResult::Values(_) => panic!("expected nodes"),
    }
}

fn forum_values(query: &str) -> Vec<String> {
    let a = forum();
    match quarb::run(query, &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    }
}

#[test]
fn views_are_containers() {
    // views join the catalog beside the tables
    assert_eq!(forum_nodes("/*"), vec!["/cookies", "/ips", "/posts"]);
    // a single-column view's rows are named by that column, the way
    // a single-column primary key names a table's rows
    assert_eq!(forum_nodes("/cookies/ck-2"), vec!["/cookies/ck-2"]);
    assert_eq!(forum_values("/ips/* @| count"), vec!["3"]);
}

#[test]
fn declared_refs_are_crosslinks() {
    // the refs document supplies what the schema never declared:
    // forward, reverse, and resolution — the full fabric
    assert_eq!(forum_nodes("/posts/1->cookie"), vec!["/cookies/ck-1"]);
    assert_eq!(forum_values("/posts/1::ip-->::id"), vec!["ip-a"]);
    assert_eq!(
        forum_nodes("/cookies/ck-2<-cookie"),
        vec!["/posts/2", "/posts/3"]
    );
}

#[test]
fn declared_refs_quantify() {
    // the bipartite closure: cookie -> its posts -> their ips ->
    // other posts there -> their cookies, transitively. The edge is
    // entered by the matched column and left by the other, so the
    // undirected value graph needs no alternation.
    assert_eq!(
        forum_values("/cookies/ck-1(<-cookie->ip<-ip->cookie)+::id"),
        vec!["ck-2", "ck-3"]
    );
    // ck-9 shares no ip: a different component
    assert_eq!(
        forum_values("/cookies/ck-9(<-cookie->ip<-ip->cookie)+::id @| count"),
        vec!["0"]
    );
}

#[test]
fn scoped_refs_and_precedence() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE users (id TEXT PRIMARY KEY, boss TEXT);
        CREATE TABLE rooms (id TEXT PRIMARY KEY, owner TEXT REFERENCES users(id));
        INSERT INTO users VALUES ('u1', NULL), ('u2', 'u1');
        INSERT INTO rooms VALUES ('r1', 'u2');
        "#,
    )
    .unwrap();
    // a scoped field binds only in its table; a declared FK wins
    // over a refs entry on the same column; a container's key
    // pointing at the container itself is the identity, not an edge
    let refs = [
        ("users.boss".to_string(), "users".to_string()),
        ("owner".to_string(), "rooms".to_string()),
        ("id".to_string(), "users".to_string()),
    ];
    let a = SqliteAdapter::load_with_refs(&conn, &refs).unwrap();
    let run_nodes = |q: &str| match quarb::run(q, &a).unwrap() {
        quarb::QueryResult::Nodes(ns) => ns
            .into_iter()
            .map(|n| a.locator(n))
            .collect::<Vec<String>>(),
        _ => panic!("expected nodes"),
    };
    // users.boss: scoped declaration works (self-referencing table)
    assert_eq!(run_nodes("/users/u2->boss"), vec!["/users/u1"]);
    // rooms.owner: the declared FK to users still wins over the
    // refs entry pointing at rooms
    assert_eq!(run_nodes("/rooms/r1->owner"), vec!["/users/u2"]);
    // users.id: no self-loop was synthesized
    assert!(run_nodes("/users/u1->id").is_empty());
}

#[test]
fn headless_arrow_walks_both_directions() {
    // `--` follows the crosslink whichever way it exists here: from
    // a value node it is the backlink fan, from an edge row the
    // outgoing reference — so the bipartite closure spells without
    // direction claims, and the wildcard form walks the whole
    // component (both node kinds).
    assert_eq!(forum_nodes("/posts/1--cookie"), vec!["/cookies/ck-1"]);
    assert_eq!(
        forum_nodes("/cookies/ck-2--cookie"),
        vec!["/posts/2", "/posts/3"]
    );
    assert_eq!(
        forum_values("/cookies/ck-1(--cookie--ip--ip--cookie)+::id"),
        vec!["ck-2", "ck-3"]
    );
    // ck-1 .. ck-3 chain over ip-a/ip-b: the component holds the
    // other two cookies and both ips.
    assert_eq!(
        forum_values("/cookies/ck-1(--*--*)+::id @| count"),
        vec!["4"]
    );
}

#[test]
fn headless_arrow_union_on_self_reference() {
    // On a self-referencing FK the headless arrow is the union of
    // both directions: manager and reports under one matcher.
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE employees (
          id INTEGER PRIMARY KEY,
          name TEXT,
          manager_id INTEGER REFERENCES employees(id)
        );
        INSERT INTO employees VALUES
          (1, 'Ada', NULL),
          (2, 'Bo',  1),
          (3, 'Cy',  1),
          (4, 'Dee', 2);
        "#,
    )
    .unwrap();
    let a = SqliteAdapter::load(&conn).unwrap();
    let vals = |q: &str| match quarb::run(q, &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        _ => panic!("expected values"),
    };
    // Bo's neighbors under manager_id: his manager and his report.
    assert_eq!(vals("/employees/2--manager::name"), vec!["Ada", "Dee"]);
    // The whole org is one undirected component from any seat.
    assert_eq!(vals("/employees/4(--manager)+::name @| count"), vec!["3"]);
}

/// JSON-column prefilter identity on an adversarial table: mixed
/// number/string/null/invalid rows, numeric-coercing literals —
/// the filtered fetch (superset prefilter) re-running the ORIGINAL
/// query equals the plain scan.
#[test]
fn json_prefilter_matches_scan_on_adversarial_rows() {
    let dir = std::env::temp_dir().join("quarb-sqlite-jsonpre-test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("coerce.db");
    let _ = std::fs::remove_file(&path);
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            r#"CREATE TABLE t (id INTEGER PRIMARY KEY, j TEXT);
             INSERT INTO t VALUES
               (1,'{"x":150}'),(2,'{"x":"150"}'),(3,'{"x":"abc"}'),
               (4,'{"x":null}'),(5,'not json at all'),(6,'{"y":1}'),
               (7,'{"x":"150.0"}'),(8,'{"x":150.0}');"#,
        )
        .unwrap();
    }
    let run = |a: &SqliteAdapter, q: &str| -> Vec<String> {
        match quarb::run(q, a).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
            _ => panic!("expected values"),
        }
    };
    for q in [
        "/t/*[/j/x:: = \"150\"]::id",
        "/t/*[/j/x:: > 100]::id",
        "/t/*[/j/x:: != \"150\"]::id",
        "/t/*[/j/x:: > \"a\"]::id",
        "/t/*[/j/x]::id",
    ] {
        let plan = quarb_sql::partial_pushdown(q, Some(quarb_sql::Dialect::Sqlite))
            .unwrap_or_else(|| panic!("no partial plan for {q}"));
        let filtered = SqliteAdapter::open_filtered(&path, &plan.table, &plan.where_sql).unwrap();
        filtered.prefetch(&plan.table).unwrap();
        let plain = SqliteAdapter::open(&path).unwrap();
        assert_eq!(run(&filtered, q), run(&plain, q), "query: {q}");
    }
}

/// A prefilter the server rejects surfaces through prefetch — the
/// caller falls back to the scan instead of answering empty.
#[test]
fn prefetch_surfaces_bad_filter() {
    let dir = std::env::temp_dir().join("quarb-sqlite-prefetch-test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("pf.db");
    let _ = std::fs::remove_file(&path);
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE t (id INTEGER PRIMARY KEY, x TEXT);
             INSERT INTO t VALUES (1,'a');",
        )
        .unwrap();
    }
    let bad = SqliteAdapter::open_filtered(&path, "t", "no_such_function(x)").unwrap();
    assert!(bad.prefetch("t").is_err());
    let good = SqliteAdapter::open_filtered(&path, "t", "x = 'a'").unwrap();
    assert!(good.prefetch("t").is_ok());
}

/// A column the schema types JSON declares its cells' notation
/// (spec: Grafting), whichever way the database was read: from its
/// file, from an open connection, from its bytes. The eager load
/// (a connection, bytes: what the browser hands over) lost the
/// declaration, so `payload<json>/user/name` answered nothing
/// there and the cell's children were none.
#[test]
fn a_loaded_database_declares_its_json_columns() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE events (id INTEGER PRIMARY KEY, kind TEXT, payload JSON);
        INSERT INTO events VALUES (1, 'login', '{"user": {"name": "ada"}, "ip": "10.0.0.7"}');
        "#,
    )
    .unwrap();
    let declared = |a: &SqliteAdapter| {
        let events = a.children_named(a.root(), "events")[0];
        let row = a.children(events)[0];
        (
            a.declared_notation(a.children_named(row, "payload")[0]),
            a.declared_notation(a.children_named(row, "kind")[0]),
        )
    };
    let loaded = SqliteAdapter::load(&conn).unwrap();
    assert_eq!(declared(&loaded), (Some("json".to_string()), None));
    // the same database from its bytes, and from its file
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audit.db");
    conn.execute(&format!("VACUUM INTO '{}'", path.display()), [])
        .unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let from_bytes = SqliteAdapter::from_bytes(&bytes).unwrap();
    assert_eq!(declared(&from_bytes), (Some("json".to_string()), None));
    let opened = SqliteAdapter::open(&path).unwrap();
    assert_eq!(declared(&opened), (Some("json".to_string()), None));
}

/// The order a plan owes, written by the driver, against the engine's
/// own evaluation: a sort by a numeric column (a null key last, the
/// ties in the table's order), descending, reversed, the first rows,
/// the groups of a fold as they first appear, each over rows stored
/// out of key order with NULLs and ties. The rows the plan answers
/// are the scan's, in its order (0.69: these were refused before).
#[test]
fn a_plans_own_order_is_the_scans() {
    let path = std::env::temp_dir().join(format!("quarb-sqlite-order-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT, pages INTEGER, year INTEGER);
        INSERT INTO books VALUES
          (7, 'Anna Karenina', 320, 1877), (2, 'Iliad', NULL, -750), (5, 'Resurrection', 250, 1899),
          (1, 'Odyssey', 320, -725), (9, 'Aeneid', 250, -19), (4, 'Tom Sawyer', NULL, 1876),
          (3, 'Histories', 700, -430), (8, 'La divina commedia', 3000, 1320);
        CREATE TABLE loose (n INTEGER, t TEXT);
        INSERT INTO loose VALUES (3, 'c'), (1, 'a'), (2, 'b'), (1, 'd');
        "#,
    )
    .unwrap();
    drop(conn);
    let cases = [
        "/books/* @| sort_by(::pages) | ::id",
        "/books/* @| sort_by(::pages; --desc) | ::id",
        "/books/* @| sort_by(::pages) @| reverse | ::id",
        "/books/* @| sort_by(::pages; --desc) @| reverse | ::id",
        "/books/* @| sort_by(::pages) @| [..3] | ::id",
        "/books/* @| sort_by(::pages; --desc) @| [..2] | %(::id; ::title)",
        "/books/* @| sort_by(::pages) @| reverse @| [..3] | ::id",
        "/books/*[::year > 0] @| sort_by(::pages) | ::id",
        "/books/*[::year > 0] @| sort_by(::year; --desc) @| [..2] | ::title",
        "/books/* @| [..3] | ::id",
        "/books/*[::pages != null] @| [..2] | ::title",
        "/books/* @| reverse | ::id",
        "/books/* @| reverse @| [..2] | ::id",
        "/books/* @| sort_by(::pages) @| count",
        "/books/* | .p(::pages) @|{.p} count | .n | %.",
        "/books/* | ::year | .p(::pages) @|{.p} max | .latest | %.",
        "/books/*[::year < 1900] | .p(::pages) @|{.p} count | .n | [$_ > 1] | %.",
        "/books/* | .p(::pages) @|{.p} count",
        // top and bottom: the rows whose key is not null
        "/books/* @| top(3; ::pages) | ::id",
        "/books/* @| bottom(3; ::pages) | %(::id; ::pages)",
        "/books/* @| top(50; ::pages) | ::id",
        "/books/*[::year > 0] @| bottom(2; ::year) | ::title",
        // a table with no primary key is read by its rowid
        "/loose/* @| sort_by(::n) | ::t",
        "/loose/* @| top(2; ::n) | ::t",
        "/loose/* @| [..2] | ::t",
        "/loose/* | .k(::n) @|{.k} count | .c | %.",
    ];
    for q in cases {
        let plan = quarb_sql::pushdown(q, Some(quarb_sql::Dialect::Sqlite))
            .unwrap_or_else(|| panic!("expected pushdown for {q}"));
        let (_, rows) = quarb_sqlite::raw_query(&path, &plan.sql, &order_of(&plan), None).unwrap();
        let pushed: Vec<String> = rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join("|")
            })
            .collect();
        let adapter = SqliteAdapter::open(&path).unwrap();
        let scanned: Vec<String> = match quarb::run(q, &adapter).unwrap() {
            quarb::QueryResult::Values(vs) => vs
                .iter()
                .map(|v| match v {
                    quarb::Value::Record(fields) => fields
                        .iter()
                        .map(|(_, v)| v.to_string())
                        .collect::<Vec<_>>()
                        .join("|"),
                    other => other.to_string(),
                })
                .collect(),
            quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| adapter.locator(n)).collect(),
        };
        assert!(!scanned.is_empty(), "{q}");
        assert_eq!(pushed, scanned, "{q}");
    }
    let _ = std::fs::remove_file(path);
}

/// A table joined to itself (0.71): the joined side stands in the
/// statement under an alias, and the driver writes the second key of
/// the order under it. The plan named the table twice, which SQLite
/// rejects as ambiguous, so such a query always fell back to the
/// scan. The plan's rows are the scan's, in its order.
#[test]
fn a_table_joined_to_itself_is_aliased() {
    let path = std::env::temp_dir().join(format!("quarb-sqlite-self-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE employees (id INTEGER PRIMARY KEY, name TEXT,
          manager_id INTEGER REFERENCES employees(id), salary INTEGER);
        INSERT INTO employees VALUES
          (6, 'Faust', NULL, 280), (1, 'Ada', NULL, 300), (3, 'Cleo', 1, 220),
          (2, 'Byron', 1, 200), (5, 'Eve', 2, 160), (4, 'Dante', 2, 150), (7, 'Gauss', 6, 90);
        "#,
    )
    .unwrap();
    drop(conn);
    let on = "/employees/*[::manager_id = $$0::id";
    let cases = [
        format!("/employees/* <=>* {on}] | %(boss = ::name; report = $$1::name)"),
        format!("/employees/* <=>*? {on}] | %(boss = ::name; report = $$1::name)"),
        format!("/employees/* <=>* {on} && ::salary > 155] | %(boss = ::name; report = $$1::name)"),
        format!("/employees/*[::salary > 250] <=>* {on}] | %(b = ::name; pay = $$1::salary)"),
        format!("/employees/* <=>* {on} && ::salary < $$0::salary] | %(b = ::id; r = $$1::id)"),
        format!("/employees/* <=>* {on} && $$0::manager_id != null] | %(b = ::id; r = $$1::id)"),
        format!("/employees/* .B <=>* {on}] .R | %(boss = $$.B::name; report = $$.R::name)"),
        format!("/employees/* <=>* {on}] @| count"),
        format!("/employees/* <=>* {on}] | $$1::salary @| sum"),
        // the first witness: the joined side bound by its key
        "/employees/* <=> /employees/*[::id = $$0::manager_id] | %(w = ::name; b = $$1::name)"
            .to_string(),
    ];
    for q in &cases {
        let plan = quarb_sql::pushdown(q, Some(quarb_sql::Dialect::Sqlite))
            .unwrap_or_else(|| panic!("expected pushdown for {q}"));
        assert!(
            plan.sql.contains(" JOIN employees employees_2 ON "),
            "{q}: {}",
            plan.sql
        );
        let (_, rows) = quarb_sqlite::raw_query(
            &path,
            &plan.sql,
            &order_of(&plan),
            plan.join_left
                .as_ref()
                .map(|(t, c)| (t.as_str(), c.as_slice())),
        )
        .unwrap_or_else(|e| panic!("{q}: {e}: {}", plan.sql));
        let pushed: Vec<String> = rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join("|")
            })
            .collect();
        let adapter = SqliteAdapter::open(&path).unwrap();
        let scanned: Vec<String> = match quarb::run(q, &adapter).unwrap() {
            quarb::QueryResult::Values(vs) => vs
                .iter()
                .map(|v| match v {
                    quarb::Value::Record(fields) => fields
                        .iter()
                        .map(|(_, v)| v.to_string())
                        .collect::<Vec<_>>()
                        .join("|"),
                    other => other.to_string(),
                })
                .collect(),
            quarb::QueryResult::Nodes(_) => panic!("expected values for {q}"),
        };
        assert!(!pushed.is_empty(), "{q}");
        assert_eq!(pushed, scanned, "{q}: {}", plan.sql);
    }
    let _ = std::fs::remove_file(&path);
}

/// A negation inside a join's condition (0.71). The engine reads a
/// key comparison there as unknown for a null on either side and
/// every other test as true or false; unknown passes through `!`.
/// SQL's NOT, AND and OR keep the same table, so a negation over a
/// key comparison is SQL's own, with every other test beneath it
/// made two-valued. Held against the scan over null keys on both
/// sides, for the every-witness join and its outer form.
#[test]
fn a_negation_inside_a_join_condition_is_the_scans() {
    let path = std::env::temp_dir().join(format!("quarb-sqlite-neg-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE t (id INTEGER PRIMARY KEY, n INTEGER, m INTEGER, tag TEXT);
        INSERT INTO t VALUES (1,1,1,'a'), (2,10,9,'b'), (3,3,NULL,'c'), (4,NULL,4,NULL),
          (5,7,8,'a'), (6,NULL,NULL,'b');
        CREATE TABLE u (id INTEGER PRIMARY KEY, t_n INTEGER, v INTEGER, code TEXT);
        INSERT INTO u VALUES (1,1,1,'abc'), (2,10,NULL,'x'), (3,3,4,NULL), (4,NULL,9,'abc'),
          (5,7,8,'q'), (6,7,NULL,NULL), (7,1,2,'abc');
        "#,
    )
    .unwrap();
    drop(conn);
    let conditions = [
        "!(::v > $$0::m)",
        "!(::v = $$0::m)",
        "!(::v != $$0::m)",
        "!(::v = $$0::m || ::v > 5)",
        "!(::v = $$0::m && ::code = \"abc\")",
        "!(!(::v = $$0::m))",
        "!(::v = $$0::m || ::code = null)",
        "!($$0::m = null || ::v > $$0::m)",
        "(!(::v = $$0::m) || ::v > 7)",
        // no key comparison beneath: true or false, like any other
        "!(::v > 5)",
        "!(::code = \"abc\")",
    ];
    for cond in conditions {
        for join in ["<=>*", "<=>*?"] {
            let q =
                format!("/t/* {join} /u/*[::t_n = $$0::n && {cond}] | %(t = ::id; u = $$1::id)");
            let plan = quarb_sql::pushdown(&q, Some(quarb_sql::Dialect::Sqlite))
                .unwrap_or_else(|| panic!("expected pushdown for {q}"));
            let (_, rows) = quarb_sqlite::raw_query(&path, &plan.sql, &order_of(&plan), None)
                .unwrap_or_else(|e| panic!("{q}: {e}: {}", plan.sql));
            let pushed: Vec<String> = rows
                .iter()
                .map(|r| {
                    r.iter()
                        .map(|v| v.to_string())
                        .collect::<Vec<_>>()
                        .join("|")
                })
                .collect();
            let adapter = SqliteAdapter::open(&path).unwrap();
            let scanned: Vec<String> = match quarb::run(&q, &adapter).unwrap() {
                quarb::QueryResult::Values(vs) => vs
                    .iter()
                    .map(|v| match v {
                        quarb::Value::Record(fields) => fields
                            .iter()
                            .map(|(_, v)| v.to_string())
                            .collect::<Vec<_>>()
                            .join("|"),
                        other => other.to_string(),
                    })
                    .collect(),
                quarb::QueryResult::Nodes(_) => panic!("expected values for {q}"),
            };
            assert!(!pushed.is_empty(), "{q}");
            assert_eq!(pushed, scanned, "{q}: {}", plan.sql);
        }
    }
    let _ = std::fs::remove_file(&path);
}

/// A SQLite before 3.43 adds floats by a plain total, so a plan that
/// holds a sum is not run on a build linked against one (0.72). The
/// library this build carries adds as the engine does.
#[test]
fn a_sum_is_the_engines_from_sqlite_3_43() {
    assert!(!quarb_sqlite::adds_carefully(3_042_000));
    assert!(!quarb_sqlite::adds_carefully(3_039_005));
    assert!(quarb_sqlite::adds_carefully(3_043_000));
    assert!(quarb_sqlite::adds_carefully(3_053_002));
    assert!(quarb_sqlite::adds_carefully(rusqlite::version_number()));
    assert!(quarb_sqlite::plain_sum_refusal().is_none());
}

/// Whether a numeric column holds a text is asked beside the plan's
/// statement (0.75: asked first, it doubled a pushed statement over
/// an unindexed column, a read of every row for each column). The
/// catalog a plan is held against ahead takes each affinity at its
/// word; the questions are asked on connections of their own; and
/// the door's whole catalog, their answers in it, is what
/// `column_catalog` answers alone, whether the questions were asked
/// ahead, were only noted, or were never named.
#[test]
fn a_door_asks_of_a_columns_texts_beside_the_statement() {
    let dir = std::env::temp_dir().join(format!("quarb-sqlite-ahead-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("loose.db");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE loose (id INTEGER PRIMARY KEY, qty INTEGER, price REAL, note TEXT);
             INSERT INTO loose VALUES (1, 5, 1.5, 'a'), (2, 'many', 2.5, 'b'), (3, 1, 0.1, 'c');
             CREATE TABLE tight (id INTEGER PRIMARY KEY, qty INTEGER, price REAL);
             INSERT INTO tight VALUES (1, 5, 1.5), (2, 3, 2.5);",
        )
        .unwrap();
    }
    let tables = ["loose", "tight"];
    let numeric: Vec<String> = ["qty", "price"].map(String::from).to_vec();
    let alone = quarb_sqlite::column_catalog(&path, &tables, &numeric).unwrap();
    // (name, holds numbers, json, exact text), table after table:
    // `loose.qty` holds a text, every other numeric column none
    let numbers = |catalog: &[(String, bool, bool, bool)]| -> Vec<bool> {
        catalog.iter().map(|c| c.1).collect()
    };
    assert_eq!(
        numbers(&alone),
        [true, false, true, false, true, true, true]
    );
    // ahead: every affinity at its word
    let door = quarb_sqlite::PlanDoor::open(&path).unwrap();
    let ahead = door.column_catalog_ahead(&tables, &numeric).unwrap();
    assert_eq!(numbers(&ahead), [true, true, true, false, true, true, true]);
    // asked beside, and the whole catalog is the one asked alone
    door.ask_ahead();
    assert_eq!(door.column_catalog(&tables, &numeric).unwrap(), alone);
    // answered once: asked again, the same
    door.ask_ahead();
    assert_eq!(door.column_catalog(&tables, &numeric).unwrap(), alone);
    // noted and never asked ahead: asked when the answer is wanted
    let door = quarb_sqlite::PlanDoor::open(&path).unwrap();
    door.column_catalog_ahead(&tables, &numeric).unwrap();
    assert_eq!(door.column_catalog(&tables, &numeric).unwrap(), alone);
    // a door dropped while its questions are asked leaves them be
    let door = quarb_sqlite::PlanDoor::open(&path).unwrap();
    door.column_catalog_ahead(&tables, &numeric).unwrap();
    door.ask_ahead();
    drop(door);
    // a connection beside that cannot be opened (the file's name is
    // gone; the door holds the file still): the door asks for
    // itself, as it did before any question was asked beside
    let gone = dir.join("gone.db");
    std::fs::copy(&path, &gone).unwrap();
    let door = quarb_sqlite::PlanDoor::open(&gone).unwrap();
    door.column_catalog_ahead(&tables, &numeric).unwrap();
    std::fs::remove_file(&gone).unwrap();
    door.ask_ahead();
    assert_eq!(door.column_catalog(&tables, &numeric).unwrap(), alone);
}

/// One door answers a plan's questions over one connection (the
/// review of 2026-11-23, adapters R4): the catalog its column types
/// are held against and the statement, asked of the same door one
/// after the other and plan after plan, are what `column_catalog`
/// and `raw_query` answer, each of which opens the file for itself.
#[test]
fn one_door_answers_a_plans_questions() {
    let dir = std::env::temp_dir().join(format!("quarb-sqlite-door-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("music.db");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE albums (id INTEGER PRIMARY KEY, title TEXT);
             CREATE TABLE tracks (id INTEGER PRIMARY KEY, title TEXT, secs INTEGER, price REAL,
                                  album_id INTEGER REFERENCES albums(id));
             INSERT INTO albums VALUES (1,'The Planets'), (2,'Suites');
             INSERT INTO tracks VALUES (1,'Mars',430,1.29,1), (2,'Venus',480,0.99,1),
               (3,'Jupiter',470,1.29,1), (4,'Bourree',95,0.99,2);",
        )
        .unwrap();
    }
    let door = quarb_sqlite::PlanDoor::open(&path).unwrap();
    for q in [
        "/tracks/*[::secs > 100]::title",
        "/tracks/* | ::price @| sum",
        "/tracks/* @| sort_by(::secs) @| [..2] | ::title",
        "/tracks/* | .a(::album_id) @|{.a} count | .n | %.",
        "/tracks/* <=> /albums/*[::id = $$0::album_id] | %(t = ::title; a = $$1::title)",
    ] {
        let plan = quarb_sql::pushdown(q, Some(quarb_sql::Dialect::Sqlite))
            .unwrap_or_else(|| panic!("{q} is not pushed"));
        let tables: Vec<&str> = plan.tables.iter().map(String::as_str).collect();
        let numeric = &plan.column_types.numeric;
        assert_eq!(
            door.column_catalog(&tables, numeric).unwrap(),
            quarb_sqlite::column_catalog(&path, &tables, numeric).unwrap(),
            "{q}"
        );
        let join = plan
            .join_left
            .as_ref()
            .map(|(t, c)| (t.as_str(), c.as_slice()));
        let asked = door.raw_query(&plan.sql, &order_of(&plan), join).unwrap();
        let alone = quarb_sqlite::raw_query(&path, &plan.sql, &order_of(&plan), join).unwrap();
        assert_eq!(format!("{asked:?}"), format!("{alone:?}"), "{q}");
        assert!(!asked.1.is_empty(), "{q}");
    }
    // a plan the catalog declines is declined by the door alike
    let refused = quarb_sql::pushdown(
        "/albums/* <=> /tracks/*[::album_id = $$0::id] | %(a = ::title)",
        Some(quarb_sql::Dialect::Sqlite),
    )
    .unwrap();
    let join = refused
        .join_left
        .as_ref()
        .map(|(t, c)| (t.as_str(), c.as_slice()));
    let told = |r: Result<_, quarb_sqlite::SqliteError>| match r {
        Ok::<(Vec<String>, Vec<Vec<quarb::Value>>), _>(_) => panic!("the join was run"),
        Err(e) => e.to_string(),
    };
    assert_eq!(
        told(door.raw_query(&refused.sql, &order_of(&refused), join)),
        told(quarb_sqlite::raw_query(
            &path,
            &refused.sql,
            &order_of(&refused),
            join
        ))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A foreign key of several columns declares no reference (the
/// user's ruling of 2026-11-29, relayed by lang: "R1 now"; spec: a
/// table with foreign keys). No one column of it names the row the
/// whole key names: each column was read as a reference of its own,
/// so a note on seat (A, 2) resolved through `hall` to the first seat
/// of hall A, another holder's, in silence.
#[test]
fn a_key_of_several_columns_declares_no_reference() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        r#"
        CREATE TABLE halls (name TEXT PRIMARY KEY, city TEXT);
        CREATE TABLE seats (
          hall TEXT, n INTEGER, holder TEXT,
          PRIMARY KEY (hall, n)
        );
        CREATE TABLE notes (
          id INTEGER PRIMARY KEY,
          hall TEXT, n INTEGER, body TEXT,
          venue TEXT REFERENCES halls(name),
          FOREIGN KEY (hall, n) REFERENCES seats(hall, n)
        );
        INSERT INTO halls VALUES ('A', 'Athens'), ('B', 'Rome');
        INSERT INTO seats VALUES ('A', 1, 'Homer'), ('A', 2, 'Virgil'), ('B', 1, 'Dante');
        INSERT INTO notes VALUES (1, 'A', 2, 'x', 'A'), (2, 'B', 1, 'y', 'B');
        "#,
    )
    .unwrap();
    let a = SqliteAdapter::load(&conn).unwrap();
    let values = |q: &str| match quarb::run(q, &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(ns) => ns.into_iter().map(|n| a.locator(n)).collect(),
    };
    // the key of one column beside it is the reference it was
    assert_eq!(values("/notes/*::venue-->::city"), ["Athens", "Rome"]);
    assert_eq!(values("/notes/*->venue::city"), ["Athens", "Rome"]);
    // a column of the key of two declares no target: the resolution
    // step is refused, as over any property that declares none
    for column in ["hall", "n"] {
        let said = quarb::run(&format!("/notes/*::{column}-->::holder"), &a)
            .unwrap_err()
            .to_string();
        assert!(
            said.contains(&format!(
                "'::{column}-->' needs a reference label here: the property declares no target"
            )),
            "{said}"
        );
    }
    // and no edge is labelled by it: the one edge out of a note is
    // its venue's, and nothing points at a seat
    assert_eq!(values("/notes/*->*"), ["/halls/A", "/halls/B"]);
    assert_eq!(values("/seats/*<-* @| count"), ["0"]);
    // the row is read whole, the key's columns as the values they are
    assert_eq!(
        values("/notes/1 | %(::hall; ::n)"),
        [r#"%(hall = "A"; n = 2)"#]
    );
}

/// The key the rows of a `top` are fetched by: the row id, under
/// the name a statement asks for it, of a table that has one. A view
/// and a table declared WITHOUT ROWID have none.
#[test]
fn the_rows_of_a_top_are_fetched_by_the_row_id() {
    let dir = std::env::temp_dir().join(format!("quarb-sqlite-topkey-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("lib.db");
    {
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE books (id INTEGER PRIMARY KEY, pages INTEGER);
             CREATE TABLE coded (code TEXT PRIMARY KEY, n INTEGER);
             CREATE TABLE keyed (code TEXT PRIMARY KEY, n INTEGER) WITHOUT ROWID;
             CREATE TABLE named (rowid TEXT, n INTEGER);
             CREATE VIEW seen AS SELECT id, pages FROM books;",
        )
        .unwrap();
    }
    let door = quarb_sqlite::PlanDoor::open(&path).unwrap();
    let key = |table: &str| door.top_rows_key(table).unwrap();
    assert_eq!(key("books"), Some(("rowid".to_string(), None)));
    assert_eq!(key("coded"), Some(("rowid".to_string(), None)));
    // (a column named rowid hides the row id under that name)
    assert_eq!(key("named"), Some(("_rowid_".to_string(), None)));
    assert_eq!(key("keyed"), None);
    assert_eq!(key("seen"), None);
    assert_eq!(key("nosuch"), None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a column refers to, for a plan that follows the reference in
/// its statement: the far table and its key, by the one key the
/// table declares for the column; a reference that names no column
/// lands on the far table's key.
#[test]
fn the_door_names_what_a_column_refers_to() {
    let dir = std::env::temp_dir().join(format!("quarb-sqlite-ref-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("lib.db");
    {
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE authors (id INTEGER PRIMARY KEY, name TEXT, code TEXT UNIQUE);
             CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT,
               author_id INTEGER REFERENCES authors(id), editor_id INTEGER REFERENCES authors,
               code TEXT REFERENCES authors(code), lost INTEGER REFERENCES nosuch(id));",
        )
        .unwrap();
    }
    let door = quarb_sqlite::PlanDoor::open(&path).unwrap();
    let target = |table: &str, column: &str| door.reference_target(table, column).unwrap();
    let to = |table: &str, key: &str| Some((table.to_string(), key.to_string()));
    assert_eq!(target("books", "author_id"), to("authors", "id"));
    assert_eq!(target("books", "editor_id"), to("authors", "id"));
    assert_eq!(target("books", "code"), to("authors", "code"));
    assert_eq!(target("books", "lost"), None);
    assert_eq!(target("books", "title"), None);
    assert_eq!(target("nosuch", "author_id"), None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The door of a session's line, over the adapter that stands, asks
/// the catalog the adapter read at the mount (the user's ruling of
/// 2026-12-23, L119: "the tables and the columns that a session
/// knows of a source are the ones it read at the mount, until
/// remount, whatever the kind of the source"). While the file is as
/// it was read, such a door answers a plan's questions as a door of
/// the file's own does. Once the file has moved, a name made since
/// is unknown to it, a name that is gone is still listed, and the
/// statement over it is the database's to refuse; the file as it
/// stands is asked by `columns_listed`.
#[test]
fn a_door_over_the_adapter_asks_the_catalog_read_at_the_mount() {
    let dir = std::env::temp_dir().join(format!("quarb-sqlite-held-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("music.db");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE albums (id INTEGER PRIMARY KEY, title TEXT);
         CREATE TABLE tracks (id INTEGER PRIMARY KEY, title TEXT, secs INTEGER, price REAL,
                              album_id INTEGER REFERENCES albums(id));
         CREATE TABLE codes (code TEXT PRIMARY KEY, name TEXT COLLATE NOCASE) WITHOUT ROWID;
         CREATE UNIQUE INDEX tracks_title ON tracks (title);
         CREATE VIEW long_tracks AS SELECT title FROM tracks WHERE secs > 400;
         INSERT INTO albums VALUES (1,'The Planets'), (2,'Suites');
         INSERT INTO tracks VALUES (1,'Mars',430,1.29,1), (2,'Venus',480,0.99,1),
           (3,'Jupiter',470,1.29,1), (4,'Bourree',95,0.99,2);
         INSERT INTO codes VALUES ('a','Alpha'), ('b','Beta');",
    )
    .unwrap();
    let adapter = SqliteAdapter::open(&path).unwrap();
    adapter.hold_catalog().unwrap();
    let names = |facts: Vec<(String, bool, bool, bool)>| -> Vec<String> {
        facts.into_iter().map(|fact| fact.0).collect()
    };
    let queries = [
        "/tracks/*[::secs > 100]::title",
        "/tracks/* | ::price @| sum",
        "/tracks/* @| sort_by(::secs) @| [..2] | ::title",
        "/tracks/* | .a(::album_id) @|{.a} count | .n | %.",
        "/tracks/* <=> /albums/*[::id = $$0::album_id] | %(t = ::title; a = $$1::title)",
        "/codes/*::name",
    ];
    for q in queries {
        let plan = quarb_sql::pushdown(q, Some(quarb_sql::Dialect::Sqlite))
            .unwrap_or_else(|| panic!("{q} is not pushed"));
        let tables: Vec<&str> = plan.tables.iter().map(String::as_str).collect();
        let numeric = &plan.column_types.numeric;
        let door = adapter.door().unwrap();
        assert_eq!(
            door.column_catalog(&tables, numeric).unwrap(),
            quarb_sqlite::column_catalog(&path, &tables, numeric).unwrap(),
            "{q}"
        );
        let join = plan
            .join_left
            .as_ref()
            .map(|(t, c)| (t.as_str(), c.as_slice()));
        let asked = door.raw_query(&plan.sql, &order_of(&plan), join).unwrap();
        let alone = quarb_sqlite::raw_query(&path, &plan.sql, &order_of(&plan), join).unwrap();
        assert_eq!(format!("{asked:?}"), format!("{alone:?}"), "{q}");
        assert!(!asked.1.is_empty(), "{q}");
    }
    let door = adapter.door().unwrap();
    for table in ["albums", "tracks", "codes", "long_tracks"] {
        let own = quarb_sqlite::PlanDoor::open(&path).unwrap();
        assert_eq!(
            door.column_catalog(&[table], &[]).unwrap(),
            own.column_catalog(&[table], &[]).unwrap(),
            "{table}"
        );
        assert_eq!(
            door.top_rows_key(table).unwrap(),
            own.top_rows_key(table).unwrap(),
            "{table}"
        );
    }
    assert_eq!(
        door.reference_target("tracks", "album_id").unwrap(),
        Some(("albums".to_string(), "id".to_string()))
    );
    // the file moves under the adapter: a column renamed, a table
    // made, a table dropped
    conn.execute_batch(
        "DROP VIEW long_tracks;
         ALTER TABLE tracks RENAME COLUMN secs TO seconds;
         CREATE TABLE places (id INTEGER PRIMARY KEY, name TEXT);
         DROP TABLE codes;",
    )
    .unwrap();
    let door = adapter.door().unwrap();
    // the names are the ones read at the mount
    assert_eq!(
        names(door.column_catalog(&["tracks"], &[]).unwrap()),
        vec!["id", "title", "secs", "price", "album_id"]
    );
    assert_eq!(
        names(door.column_catalog(&["places"], &[]).unwrap()),
        Vec::<String>::new()
    );
    assert_eq!(
        names(door.column_catalog(&["codes"], &[]).unwrap()),
        vec!["code", "name"]
    );
    // the file as it stands is asked itself, by the door and by a
    // door of the file's own
    assert_eq!(
        door.columns_listed("tracks").unwrap(),
        vec!["id", "title", "seconds", "price", "album_id"]
    );
    assert_eq!(door.columns_listed("places").unwrap(), vec!["id", "name"]);
    assert_eq!(door.columns_listed("codes").unwrap(), Vec::<String>::new());
    let own = quarb_sqlite::PlanDoor::open(&path).unwrap();
    assert_eq!(
        names(own.column_catalog(&["tracks"], &[]).unwrap()),
        vec!["id", "title", "seconds", "price", "album_id"]
    );
    // a plan made of the names the session holds is the database's
    // to refuse
    let plan = quarb_sql::pushdown(queries[0], Some(quarb_sql::Dialect::Sqlite)).unwrap();
    let refused = door
        .raw_query(&plan.sql, &order_of(&plan), None)
        .map(|_| ())
        .unwrap_err();
    assert_eq!(
        refused.to_string(),
        "sqlite: no such column: tracks.secs in SELECT tracks.title FROM \
         tracks WHERE tracks.secs > 100 ORDER BY tracks.id at offset 38"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A name in double quotes is a name and nothing else for the row
/// reads of the reader's own over a table: a column that another
/// program has renamed under an adapter that stands is refused, "no
/// such column", as a server refuses it, where SQLite read the name
/// as a text and every row answered the column's name. The setting
/// is off for those reads alone. A view of the user's written with a
/// text in double quotes lists and reads as it did, and a table
/// declared with one (a default, a check, a partial index) too,
/// before the rename and after it.
#[test]
fn a_column_that_is_gone_is_refused_and_a_text_in_double_quotes_still_reads() {
    let dir = std::env::temp_dir().join(format!("quarb-sqlite-names-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("works.db");
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE works (id INTEGER PRIMARY KEY, title TEXT, kind TEXT DEFAULT \"none\",
           lines INTEGER CHECK (kind != \"\"));
         INSERT INTO works (id, title, kind, lines) VALUES (1, 'Iliad', 'epic', 15693),
           (2, 'Works and Days', 'didactic', 828);
         INSERT INTO works (id, title, lines) VALUES (3, 'Shield of Heracles', 480);
         CREATE INDEX works_of_a_kind ON works (title) WHERE kind != \"none\";
         CREATE VIEW epics AS SELECT id, title, \"a text\" AS note FROM works WHERE kind = \"epic\";",
    )
    .unwrap();
    let ask = |a: &SqliteAdapter, q: &str| -> String {
        match quarb::run(q, a) {
            Ok(quarb::QueryResult::Values(vs)) => {
                format!("{:?}", vs.iter().map(|v| v.to_string()).collect::<Vec<_>>())
            }
            Ok(quarb::QueryResult::Nodes(ns)) => format!("{} nodes", ns.len()),
            Err(e) => e.to_string(),
        }
    };
    // as the file stands: the view's texts, the table's, a key
    let a = SqliteAdapter::open(&path).unwrap();
    assert_eq!(
        ask(&a, "/epics/* | %(::title; ::note)"),
        "[\"%(title = \\\"Iliad\\\"; note = \\\"a text\\\")\"]"
    );
    assert_eq!(
        ask(&a, "/works/*::kind"),
        "[\"epic\", \"didactic\", \"none\"]"
    );
    // three adapters that stand and have read nothing
    let (whole, keyed, view) = (
        SqliteAdapter::open(&path).unwrap(),
        SqliteAdapter::open(&path).unwrap(),
        SqliteAdapter::open(&path).unwrap(),
    );
    conn.execute_batch("ALTER TABLE works RENAME COLUMN kind TO genre;")
        .unwrap();
    // a whole read and a read by key of the table whose column is gone
    assert_eq!(
        ask(&whole, "/works/*::title"),
        "refused: loading table 'works': sqlite: no such column: \"kind\""
    );
    assert_eq!(
        ask(&keyed, "/works/1::title"),
        "refused: loading table 'works': sqlite: no such column: \"kind\""
    );
    // the view reads on, and an adapter opened now reads the table
    assert_eq!(
        ask(&view, "/epics/* | %(::title; ::note)"),
        "[\"%(title = \\\"Iliad\\\"; note = \\\"a text\\\")\"]"
    );
    let now = SqliteAdapter::open(&path).unwrap();
    assert_eq!(
        ask(&now, "/works/*::genre"),
        "[\"epic\", \"didactic\", \"none\"]"
    );
    assert_eq!(ask(&now, "/epics/*::note"), "[\"a text\"]");
    let _ = std::fs::remove_dir_all(&dir);
}
