//! An in-test database: catalog, keys, lazy rows, pushdown.

use quarb_duckdb::DuckdbAdapter;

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

fn fixture() -> std::path::PathBuf {
    // One database per call: the tests run in parallel, and two of
    // them writing one file left the third a half-made database.
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("quarb-duckdb-test-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.duckdb");
    let _ = std::fs::remove_file(&path);
    let conn = duckdb::Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE artists (id INTEGER PRIMARY KEY, name TEXT);
         CREATE TABLE tracks (id INTEGER PRIMARY KEY, title TEXT, secs INTEGER,
                              artist_id INTEGER REFERENCES artists(id));
         INSERT INTO artists VALUES (1,'Holst'), (2,'Bartok');
         INSERT INTO tracks VALUES (1,'Mars',430,1),(2,'Venus',480,1),(3,'Bourree',95,2);",
    )
    .unwrap();
    path
}

#[test]
fn catalog_keys_and_pushdown() {
    let path = fixture();
    let a = DuckdbAdapter::open(&path).unwrap();
    let v = |q: &str| match quarb::run(q, &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.locator(n)).collect(),
    };
    assert_eq!(v("/tracks/* @| count"), ["3"]);
    // The FK from duckdb_constraints() drives resolution.
    assert_eq!(v("/tracks/1::artist_id-->::name"), ["Holst"]);
    assert_eq!(v("/artists/2<--(::artist_id) @| count"), ["1"]);
    // The pushdown path answers identically to the scan.
    let plan = quarb_sql::pushdown("/tracks/*[::secs > 100] | %(::title)", None).unwrap();
    let (cols, rows) = quarb_duckdb::raw_query(
        &path,
        &plan.sql,
        &order_of(&plan),
        plan.join_left
            .as_ref()
            .map(|(t, c)| (t.as_str(), c.as_slice())),
    )
    .unwrap();
    assert_eq!(cols, ["title"]);
    let pushed: Vec<String> = rows.into_iter().map(|r| r[0].to_string()).collect();
    assert_eq!(pushed, ["Mars", "Venus"]);
}

// Columns outside the numeric/text families used to decode to null for
// every row (the catch-all leaned on ValueRef::as_str(), which only
// succeeds for Text). Each of these types must now read as a value.
#[test]
fn non_text_columns_decode() {
    let dir = std::env::temp_dir().join("quarb-duckdb-test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("typed.duckdb");
    let _ = std::fs::remove_file(&path);
    let conn = duckdb::Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE events (id INTEGER PRIMARY KEY, ts TIMESTAMP, day DATE,
                              amount DECIMAL(10,2), big HUGEINT);
         INSERT INTO events VALUES
           (1, TIMESTAMP '2021-06-15 12:30:00', DATE '2021-06-15', 19.99,
            100000000000000000000),
           (2, TIMESTAMP '2020-01-01 00:00:00', DATE '2020-01-01', 5.00, 42);",
    )
    .unwrap();
    let a = DuckdbAdapter::open(&path).unwrap();
    let v = |q: &str| match quarb::run(q, &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.locator(n)).collect(),
    };
    // TIMESTAMP lands on the timeline; a DATE prints as a bare date.
    assert_eq!(v("/events/1::ts"), ["2021-06-15T12:30:00"]);
    assert_eq!(v("/events/1::day"), ["2021-06-15"]);
    // DECIMAL joins the numeric family as a float.
    assert_eq!(v("/events/1::amount"), ["19.99"]);
    // HUGEINT narrows when it fits, keeps its decimal text when it can't.
    assert_eq!(v("/events/2::big"), ["42"]);
    assert_eq!(v("/events/1::big"), ["100000000000000000000"]);
}

/// A blob holds bytes (spec: Bytes; the user's ruling of 2026-12-05,
/// AS102: bytes on every driver). The cell answered its hex digits as
/// a text. A UUID is no blob and stays the text it is written as.
#[test]
fn a_blob_is_bytes_and_a_uuid_keeps_its_text() {
    let dir = std::env::temp_dir().join("quarb-duckdb-test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("blobs.duckdb");
    let _ = std::fs::remove_file(&path);
    let conn = duckdb::Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE files (id INTEGER PRIMARY KEY, body BLOB, tag UUID);
         INSERT INTO files VALUES
           (1, '\\x01\\xFF'::BLOB, '0193a0c8-0000-7000-8000-000000000001'),
           (2, NULL, NULL);",
    )
    .unwrap();
    drop(conn);
    let a = DuckdbAdapter::open(&path).unwrap();
    let v = |q: &str| match quarb::run(q, &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.locator(n)).collect(),
    };
    assert_eq!(v("/files/1::body | type"), ["bytes"]);
    assert_eq!(v("/files/1::body | hex"), ["01ff"]);
    assert_eq!(v("/files/1::tag | type"), ["text"]);
    assert_eq!(v("/files/1::tag"), ["0193a0c8-0000-7000-8000-000000000001"]);
    assert_eq!(v("/files/2::body | type"), ["null"]);
    // bytes have no text: a substring test finds none of them
    assert_eq!(v(r#"/files/*[::body *= "x"] @| count"#), ["0"]);
}

// A step reads the rows it lands on (`WHERE key IN (…)`), not the
// table; the answers are those of a table read whole.
#[test]
fn steps_read_by_key() {
    let path = fixture();
    let v = |q: &str| {
        let a = DuckdbAdapter::open(&path).unwrap();
        match quarb::run(q, &a).unwrap() {
            quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
            quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.locator(n)).collect(),
        }
    };
    assert_eq!(
        v(
            "/tracks/3::artist_id--> | %(::name; t = (^/tracks:::loaded); \
           a = (^/artists:::loaded); n = (^/artists:::\"n-loaded\"))"
        ),
        [r#"%(name = "Bartok"; t = false; a = false; n = 1)"#]
    );
    assert_eq!(
        v("/artists/1<-artist | %(::title; t = (^/tracks:::loaded))"),
        [
            r#"%(title = "Mars"; t = false)"#,
            r#"%(title = "Venus"; t = false)"#
        ]
    );
    assert_eq!(v("/tracks/2::title"), ["Venus"]);
    assert_eq!(v("/tracks/99::title"), Vec::<String>::new());
    // a row read by key knows its place once asked (the table is
    // then read to find it)
    assert_eq!(v("/tracks/3:::rowid"), ["3"]);
    // a listing still reads the table whole
    assert_eq!(
        v("/tracks/* @| count | %(n = $_; t = (^/tracks:::loaded))"),
        [r#"%(n = 3; t = true)"#]
    );
}

#[test]
fn the_catalog_estimates_a_table_before_any_scan() {
    let path = fixture();
    let a = DuckdbAdapter::open(&path).unwrap();
    let plan = quarb::Query::parse("/tracks/*[::title = \"Mars\"]", &a)
        .unwrap()
        .plan(&a);
    let step = &plan.branches[0].steps[1];
    assert_eq!(step.pushed, Some(vec![true]));
    let e = step.estimate.clone().unwrap();
    assert_eq!(e.nodes, (0, 3));
    assert_eq!(e.latency, quarb::Latency::Local);
    let whole = quarb::Query::parse("/tracks/*", &a).unwrap().plan(&a);
    assert_eq!(whole.estimate().unwrap().nodes, (0, 3));
    assert_eq!(
        whole.estimate().unwrap().confidence,
        quarb::Confidence::Bound
    );
}

/// An every-witness plan (`<=>*`) is pushed: the rows of one driver
/// in the joined table's own order, after the driver's, both by
/// their primary keys, which is what the engine's own evaluation
/// answers (0.69: pushed on SQLite alone before). With a key missing
/// the plan could not keep that order, and declines.
#[test]
fn raw_query_orders_an_every_witness_join_by_both_keys() {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("quarb-duckdb-every-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.duckdb");
    let _ = std::fs::remove_file(&path);
    {
        // the readings are stored out of their sensors' order
        let conn = duckdb::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE owners (id INTEGER PRIMARY KEY, sensor TEXT, team TEXT);
             CREATE TABLE readings (id INTEGER PRIMARY KEY, sensor TEXT, val DOUBLE);
             CREATE TABLE loose (sensor TEXT, note TEXT);
             INSERT INTO owners VALUES (3, 'c', 'lab'), (1, 'a', 'core'), (2, 'b', 'edge');
             INSERT INTO readings VALUES (4, 'a', 1.5), (1, 'b', 7.5), (3, 'b', 3.0), (2, 'a', 5.0);
             INSERT INTO loose VALUES ('a', 'x'), ('b', 'y');",
        )
        .unwrap();
    }
    let pushed = |q: &str| -> Result<Vec<String>, String> {
        let plan = quarb_sql::pushdown(q, None).expect("pushes");
        assert!(plan.order_then.is_some() && plan.join_left.is_none());
        quarb_duckdb::raw_query(&path, &plan.sql, &order_of(&plan), None)
            .map(|(_, rows)| {
                rows.iter()
                    .map(|r| {
                        r.iter()
                            .map(|v| v.to_string())
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .collect()
            })
            .map_err(|e| e.to_string())
    };
    let scanned = |q: &str| -> Vec<String> {
        let a = DuckdbAdapter::open(&path).unwrap();
        match quarb::run(q, &a).unwrap() {
            quarb::QueryResult::Values(vs) => vs
                .iter()
                .map(|v| match v {
                    quarb::Value::Record(fields) => fields
                        .iter()
                        .map(|(_, v)| v.to_string())
                        .collect::<Vec<_>>()
                        .join(" "),
                    other => other.to_string(),
                })
                .collect(),
            other => panic!("{other:?}"),
        }
    };
    let inner =
        "/owners/* <=>* /readings/*[::sensor = $$0::sensor] | %(team = ::team; val = $$1::val)";
    let want = ["core 5.0", "core 1.5", "edge 7.5", "edge 3.0"];
    assert_eq!(scanned(inner), want);
    assert_eq!(pushed(inner).unwrap(), want);
    // the outer form keeps the driver with no pair
    let outer =
        "/owners/* <=>*? /readings/*[::sensor = $$0::sensor] | %(team = ::team; val = $$1::val)";
    // (a null prints as nothing here)
    let want = ["core 5.0", "core 1.5", "edge 7.5", "edge 3.0", "lab "];
    assert_eq!(scanned(outer), want);
    assert_eq!(pushed(outer).unwrap(), want);
    // a joined table with no primary key has no order to keep
    let keyless =
        "/owners/* <=>* /loose/*[::sensor = $$0::sensor] | %(team = ::team; n = $$1::note)";
    let refused = pushed(keyless).unwrap_err();
    assert!(
        refused.contains("by the primary key of loose, and loose has none"),
        "{refused}"
    );
}

/// The order a plan owes, written by this driver, against the
/// engine's own evaluation (as quarb-sqlite's `a_plans_own_order_is_
/// the_scans`): a numeric sort with NULLs and ties, descending,
/// reversed, the first rows, the groups of a fold as they first
/// appear, a distinct count; and the catalog's word on a column's
/// type, which decides whether such a plan is run here at all.
#[test]
fn a_plans_own_order_is_the_scans() {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("quarb-duckdb-order-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.duckdb");
    let _ = std::fs::remove_file(&path);
    {
        let conn = duckdb::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT, pages INTEGER,
                                 price DECIMAL(8,2), year BIGINT);
             INSERT INTO books VALUES
               (7, 'Anna Karenina', 320, 9.50, 1877), (2, 'Iliad', NULL, 12.00, -750),
               (5, 'Resurrection', 250, 9.50, 1899), (1, 'Odyssey', 320, NULL, -725),
               (9, 'Aeneid', 250, 7.25, -19), (4, 'Tom Sawyer', NULL, 7.25, 1876),
               (3, 'Histories', 700, 15.00, -430);",
        )
        .unwrap();
    }
    // the catalog: the integer and decimal columns numeric, the text
    // one not
    let catalog = quarb_duckdb::column_catalog(&path, &["books"]).unwrap();
    let numeric: Vec<&str> = catalog
        .iter()
        .filter(|(_, numeric, ..)| *numeric)
        .map(|(name, ..)| name.as_str())
        .collect();
    assert_eq!(numeric, ["id", "pages", "price", "year"]);
    for q in [
        "/books/* @| sort_by(::pages) | ::id",
        "/books/* @| sort_by(::pages; --desc) @| [..3] | ::title",
        "/books/* @| sort_by(::price) @| reverse | ::id",
        "/books/*[::year > 0] @| sort_by(::pages) | ::id",
        "/books/* @| [..3] | ::id",
        "/books/* @| reverse @| [..2] | %(::id; ::title)",
        "/books/* | .p(::pages) @|{.p} count | .n | %.",
        "/books/* | ::year | .p(::price) @|{.p} max | .latest | %.",
        "/books/*::pages @| unique @| count",
        "/books/* @| top(3; ::pages) | ::id",
        "/books/* @| bottom(2; ::price) | ::title",
        "/books/*[::pages != 320]::id",
        "/books/*[!(::pages > 300)] @| count",
    ] {
        let plan = quarb_sql::pushdown(q, None).unwrap_or_else(|| panic!("{q} is not pushed"));
        let (_, rows) = quarb_duckdb::raw_query(&path, &plan.sql, &order_of(&plan), None).unwrap();
        let pushed: Vec<String> = rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join("|")
            })
            .collect();
        let a = DuckdbAdapter::open(&path).unwrap();
        let scanned: Vec<String> = match quarb::run(q, &a).unwrap() {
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
            other => panic!("{other:?}"),
        };
        assert!(!scanned.is_empty(), "{q}");
        assert_eq!(pushed, scanned, "{q}");
    }
}

/// A plan's float sums in the ordered form (0.71): DuckDB adds a
/// float column across its threads, in no fixed order; `fsum(x
/// ORDER BY key)` adds in the order the scan reads the rows, the
/// same number every run. The driver says the form from its
/// catalog: a double as it is, a four-byte float widened, nothing
/// for a whole-number column (its sum is exact), and without a key
/// the plain sum.
#[test]
fn a_float_sum_is_asked_in_key_order() {
    let dir = std::env::temp_dir().join(format!("quarb-duckdb-sums-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.duckdb");
    let _ = std::fs::remove_file(&path);
    {
        let conn = duckdb::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE prices (id INTEGER PRIMARY KEY, g INTEGER, x DOUBLE, f FLOAT, n INTEGER);
             INSERT INTO prices
               SELECT i, i % 5, ((i * 7919) % 39801 + 200) / 100.0,
                      ((i * 104729) % 1000) / 8.0, i % 97
               FROM range(1, 20001) t(i);
             CREATE TABLE loose (x DOUBLE, f FLOAT);
             INSERT INTO loose VALUES (0.1, 0.5), (0.2, 0.25);
             CREATE TABLE groups (id INTEGER PRIMARY KEY, rate DOUBLE);
             INSERT INTO groups SELECT i, i / 10.0 FROM range(0, 5) t(i);",
        )
        .unwrap();
    }
    let ask = |mean, table, column| quarb_relational::FloatSum {
        mean,
        table,
        column,
        column_sql: column,
        order: vec![(table, table)],
    };
    assert_eq!(
        quarb_duckdb::float_sum_forms(
            &path,
            &[
                ask(false, "prices", "x"),
                ask(true, "prices", "x"),
                ask(false, "prices", "f"),
                ask(false, "prices", "n"),
                ask(false, "loose", "x"),
                ask(true, "loose", "f"),
            ]
        )
        .unwrap(),
        [
            Some(r#"fsum(x ORDER BY "prices"."id")"#.to_string()),
            Some(r#"favg(x ORDER BY "prices"."id")"#.to_string()),
            Some(r#"fsum((f)::DOUBLE ORDER BY "prices"."id")"#.to_string()),
            None,
            None,
            Some("avg((f)::DOUBLE)".to_string()),
        ]
    );
    // the plan names its sums; a plan that joins names none
    let plan = quarb_sql::pushdown("/prices/*[::g = 3]::x @| sum", None).unwrap();
    assert_eq!(plan.sums.len(), 1);
    assert_eq!(
        (
            plan.sums[0].text.as_str(),
            plan.sums[0].table.as_str(),
            plan.sums[0].column.as_str()
        ),
        ("SUM(prices.x)", "prices", "x")
    );
    // the ordered form is the scan's sum, the careful one, on these
    // columns, and the same on every run
    let adapter = DuckdbAdapter::open(&path).unwrap();
    // a plan that joins: the driver's key, then the joined table's
    // where every witness is bound (0.72; such a sum was left as
    // written)
    let every = quarb_sql::pushdown(
        "/groups/* <=>* /prices/*[::g = $$0::id] | $$1::x @| sum",
        None,
    )
    .unwrap();
    assert_eq!(
        every.sums[0].order,
        [
            ("groups".to_string(), "groups".to_string()),
            ("prices".to_string(), "prices".to_string())
        ]
    );
    assert_eq!(every.sums[0].table, "prices");
    for (q, column) in [
        ("/prices/*::x @| sum", "x"),
        ("/prices/*[::g = 3]::x @| sum", "x"),
        ("/prices/*::x @| mean", "x"),
        ("/prices/*::f @| sum", "f"),
        (
            "/groups/* <=>* /prices/*[::g = $$0::id] | $$1::x @| sum",
            "x",
        ),
        ("/prices/* <=> /groups/*[::id = $$0::g] | ::x @| sum", "x"),
        (
            "/prices/* <=> /groups/*[::id = $$0::g] | $$1::rate @| mean",
            "rate",
        ),
    ] {
        let plan = quarb_sql::pushdown(q, None).unwrap();
        let asked: Vec<_> = plan
            .sums
            .iter()
            .map(|s| quarb_relational::FloatSum {
                mean: s.mean,
                table: &s.table,
                column: &s.column,
                column_sql: &s.column_sql,
                order: s
                    .order
                    .iter()
                    .map(|(t, n)| (t.as_str(), n.as_str()))
                    .collect(),
            })
            .collect();
        let forms = quarb_duckdb::float_sum_forms(&path, &asked).unwrap();
        let mut sql = plan.sql.clone();
        for (s, form) in plan.sums.iter().zip(forms) {
            sql = sql.replace(
                &s.text,
                &form.unwrap_or_else(|| panic!("a form for {column}")),
            );
        }
        let scanned = match quarb::run(q, &adapter).unwrap() {
            quarb::QueryResult::Values(vs) => vs[0].to_string(),
            quarb::QueryResult::Nodes(_) => panic!("a value"),
        };
        for _ in 0..3 {
            let join = plan
                .join_left
                .as_ref()
                .map(|(t, c)| (t.as_str(), c.as_slice()));
            let (_, rows) = quarb_duckdb::raw_query(&path, &sql, &order_of(&plan), join).unwrap();
            assert_eq!(rows[0][0].to_string(), scanned, "{q}: {sql}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A first-witness join runs as SQL where the catalog shows that its
/// ON binds the joined table by a unique key (0.72: the driver
/// declined every such plan): the primary key, a UNIQUE constraint,
/// a key of two columns bound whole. Elsewhere the plan is
/// declined, and the caller scans.
#[test]
fn a_first_witness_join_is_run_where_a_unique_key_binds() {
    let dir = std::env::temp_dir().join(format!("quarb-duckdb-witness-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.duckdb");
    let _ = std::fs::remove_file(&path);
    {
        let conn = duckdb::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE codes (id INTEGER PRIMARY KEY, code INTEGER UNIQUE, part INTEGER,
               pair_a INTEGER, pair_b INTEGER, UNIQUE (pair_a, pair_b));
             INSERT INTO codes VALUES (1,10,1,1,1), (2,20,2,1,2), (3,30,NULL,2,1), (4,NULL,3,2,2);
             CREATE TABLE items (id INTEGER PRIMARY KEY, code INTEGER, part INTEGER, a INTEGER,
               b INTEGER);
             INSERT INTO items VALUES (1,10,1,1,1), (2,20,2,1,2), (3,20,9,2,1), (4,NULL,3,9,9),
               (5,30,NULL,2,2), (6,99,1,1,1);",
        )
        .unwrap();
    }
    let adapter = DuckdbAdapter::open(&path).unwrap();
    let run = |q: &str| {
        let plan = quarb_sql::pushdown(q, None).unwrap_or_else(|| panic!("expected a plan: {q}"));
        let join = plan
            .join_left
            .as_ref()
            .map(|(t, c)| (t.as_str(), c.as_slice()));
        assert!(join.is_some(), "{q}");
        (
            quarb_duckdb::raw_query(&path, &plan.sql, &order_of(&plan), join),
            plan.sql.clone(),
        )
    };
    for q in [
        "/items/* <=> /codes/*[::id = $$0::id] | %(i = ::id; c = $$1::id)",
        "/items/* <=> /codes/*[::code = $$0::code] | %(i = ::id; c = $$1::id)",
        "/items/* <=>? /codes/*[::code = $$0::code] | %(i = ::id; c = $$1::id)",
        "/items/* <=> /codes/*[::pair_a = $$0::a && ::pair_b = $$0::b] | %(i = ::id; c = $$1::id)",
    ] {
        let (answer, sql) = run(q);
        let (_, rows) = answer.unwrap_or_else(|e| panic!("{q}: {e}: {sql}"));
        let pushed: Vec<String> = rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join("|")
            })
            .collect();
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
            quarb::QueryResult::Nodes(_) => panic!("values: {q}"),
        };
        assert!(!pushed.is_empty(), "{q}");
        assert_eq!(pushed, scanned, "{q}: {sql}");
    }
    for (q, table) in [
        // a column no key covers, half of a key, and the other way round
        (
            "/items/* <=> /codes/*[::part = $$0::part] | %(i = ::id; c = $$1::id)",
            "codes",
        ),
        (
            "/items/* <=> /codes/*[::pair_a = $$0::a] | %(i = ::id; c = $$1::id)",
            "codes",
        ),
        (
            "/codes/* <=> /items/*[::code = $$0::code] | %(c = ::id; i = $$1::id)",
            "items",
        ),
    ] {
        let (answer, _) = run(q);
        let refusal = answer.err().map(|e| e.to_string()).unwrap_or_default();
        assert!(
            refusal.contains(&format!("join ON does not bind {table} by a unique key")),
            "{q}: {refusal}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// One door answers a plan's questions over one connection (the
/// review of 2026-11-23, adapters R4): the catalog, the forms of the
/// plan's float sums and the statement, asked of the same door in
/// the order the reference tool asks them and plan after plan, are
/// what the three functions answer, each of which opens the file
/// for itself. The tables' specs are read once by the door, for the
/// sums and for the order.
#[test]
fn one_door_answers_a_plans_questions() {
    let dir = std::env::temp_dir().join(format!("quarb-duckdb-door-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.duckdb");
    {
        let conn = duckdb::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE groups (id INTEGER PRIMARY KEY, rate DOUBLE);
             INSERT INTO groups SELECT i, i / 10.0 FROM range(0, 5) t(i);
             CREATE TABLE prices (id INTEGER PRIMARY KEY, g INTEGER, x DOUBLE, f FLOAT, n INTEGER);
             INSERT INTO prices
               SELECT i, i % 5, ((i * 7919) % 39801 + 200) / 100.0,
                      ((i * 104729) % 1000) / 8.0, i % 97
               FROM range(1, 2001) t(i);",
        )
        .unwrap();
    }
    let door = quarb_duckdb::PlanDoor::open(&path).unwrap();
    for q in [
        "/prices/*::x @| sum",
        "/prices/*::f @| mean",
        "/prices/*[::n > 90]::id",
        "/prices/* @| sort_by(::n) @| [..3] | ::id",
        "/prices/* | ::x | .g(::g) @|{.g} sum | .s | %.",
        "/prices/* <=> /groups/*[::id = $$0::g] | ::x @| sum",
        "/prices/* @| count",
    ] {
        let plan = quarb_sql::pushdown(q, None).unwrap_or_else(|| panic!("{q} is not pushed"));
        let tables: Vec<&str> = plan.tables.iter().map(String::as_str).collect();
        assert_eq!(
            door.column_catalog(&tables).unwrap(),
            quarb_duckdb::column_catalog(&path, &tables).unwrap(),
            "{q}"
        );
        let sums: Vec<_> = plan
            .sums
            .iter()
            .map(|s| quarb_relational::FloatSum {
                mean: s.mean,
                table: &s.table,
                column: &s.column,
                column_sql: &s.column_sql,
                order: s
                    .order
                    .iter()
                    .map(|(t, n)| (t.as_str(), n.as_str()))
                    .collect(),
            })
            .collect();
        let forms = door.float_sum_forms(&sums).unwrap();
        assert_eq!(
            forms,
            quarb_duckdb::float_sum_forms(&path, &sums).unwrap(),
            "{q}"
        );
        let mut sql = plan.sql.clone();
        for (s, form) in plan.sums.iter().zip(forms) {
            if let Some(form) = form {
                sql = sql.replace(&s.text, &form);
            }
        }
        let join = plan
            .join_left
            .as_ref()
            .map(|(t, c)| (t.as_str(), c.as_slice()));
        let asked = door.raw_query(&sql, &order_of(&plan), join).unwrap();
        let alone = quarb_duckdb::raw_query(&path, &sql, &order_of(&plan), join).unwrap();
        assert_eq!(format!("{asked:?}"), format!("{alone:?}"), "{q}: {sql}");
        assert!(!asked.1.is_empty(), "{q}");
    }
    drop(door);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `?schema=NAME` (the user's ruling AS140 (iii) of 2026-12-16): the
/// database is read in the schema the mount names, its catalogue and
/// a plan's statement alike. A table of one name in two schemas is
/// the schema's own, with its own key. A schema the database does
/// not have is refused, naming the ones it has.
#[test]
fn the_schema_the_mount_names_is_the_one_read() {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("quarb-duckdb-schema-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("shop.duckdb");
    let _ = std::fs::remove_file(&path);
    {
        let conn = duckdb::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE books (id INTEGER PRIMARY KEY, title TEXT);
             INSERT INTO books VALUES (1,'Iliad'), (2,'Odyssey');
             CREATE SCHEMA archive;
             CREATE TABLE archive.shelves (id INTEGER PRIMARY KEY, room TEXT);
             CREATE TABLE archive.scrolls (id INTEGER PRIMARY KEY, title TEXT,
                                           shelf INTEGER REFERENCES archive.shelves(id));
             CREATE TABLE archive.books (title TEXT PRIMARY KEY, lines INTEGER);
             INSERT INTO archive.shelves VALUES (1,'east room'), (2,'north room');
             INSERT INTO archive.scrolls VALUES (1,'Histories',1), (2,'Elements',2);
             INSERT INTO archive.books VALUES ('Aeneid',9896), ('Metamorphoses',11995);",
        )
        .unwrap();
    }
    let read = |a: &DuckdbAdapter, q: &str| match quarb::run(q, a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.locator(n)).collect(),
    };
    // with no schema named, `main`, as before
    let main = DuckdbAdapter::open(&path).unwrap();
    assert_eq!(read(&main, "/* | :name"), ["books"]);
    assert_eq!(read(&main, "/books/*::title"), ["Iliad", "Odyssey"]);
    assert_eq!(read(&main, "/books/2"), ["/books/2"]);
    drop(main);
    let archive = DuckdbAdapter::open_in(&path, Some("archive")).unwrap();
    assert_eq!(
        read(&archive, "/* | :name"),
        ["books", "scrolls", "shelves"]
    );
    // the table of that name there, by its own key
    assert_eq!(read(&archive, "/books/*::lines"), ["9896", "11995"]);
    assert_eq!(read(&archive, "/books/Aeneid::lines"), ["9896"]);
    // a reference declared in the schema, both ways
    assert_eq!(
        read(&archive, "/scrolls/*::shelf-->::room"),
        ["east room", "north room"]
    );
    assert_eq!(
        read(&archive, "/shelves/1<--(::shelf)::title"),
        ["Histories"]
    );
    drop(archive);
    // a plan's statement names its tables bare and finds them there
    let plan = quarb_sql::pushdown("/books/*[::lines > 10000] | %(::title)", None).unwrap();
    let door = quarb_duckdb::PlanDoor::open_in(&path, Some("archive")).unwrap();
    let (_, rows) = door
        .raw_query(
            &plan.sql,
            &order_of(&plan),
            plan.join_left
                .as_ref()
                .map(|(t, c)| (t.as_str(), c.as_slice())),
        )
        .unwrap();
    let rows: Vec<Vec<String>> = rows
        .iter()
        .map(|r| r.iter().map(|v| v.to_string()).collect())
        .collect();
    assert_eq!(rows, [["Metamorphoses"]]);
    drop(door);
    // a schema the database does not have
    let refused = match DuckdbAdapter::open_in(&path, Some("archiv")) {
        Err(e) => e.to_string(),
        Ok(_) => panic!("opened"),
    };
    assert_eq!(
        refused,
        "duckdb: schema=archiv: the database has no such schema (its schemas: archive, main)"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A table's name goes into a statement quoted, as its columns do
/// and as the other drivers write it. It was written bare in the
/// fetch and in the count, so a table the catalog listed under a
/// reserved word or a name with a space could not be read (the
/// review of 2026-12-17, bridges-sql W-10).
#[test]
fn a_table_whose_name_needs_quotes_is_read() {
    let dir = std::env::temp_dir().join(format!("quarb-duckdb-quoted-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("quoted.duckdb");
    let _ = std::fs::remove_file(&path);
    let conn = duckdb::Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE \"order\" (id INTEGER PRIMARY KEY, item TEXT);
         INSERT INTO \"order\" VALUES (1, 'lyre'), (2, 'aulos');
         CREATE TABLE \"my table\" (id INTEGER PRIMARY KEY, v INTEGER);
         INSERT INTO \"my table\" VALUES (1, 7);",
    )
    .unwrap();
    drop(conn);
    let a = DuckdbAdapter::open(&path).unwrap();
    let v = |q: &str| match quarb::run(q, &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|&n| a.locator(n)).collect(),
    };
    // the count, asked of a table not read yet
    assert_eq!(v("/order:::n-rows"), ["2"]);
    assert_eq!(v("/order/*::item"), ["lyre", "aulos"]);
    assert_eq!(v("/'my table'/*::v"), ["7"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A float that is nan is no number, and DuckDB orders one above
/// every number: a column that holds one is not numeric to a plan
/// that takes it for a number, where the type alone was taken at its
/// word. And the key the rows of a `top` are fetched by: the table's
/// one key column, where the scan reads the command's column as a
/// number, with the test that keeps a nan out of the order.
#[test]
fn a_column_holding_a_nan_is_no_number_to_a_plan() {
    let dir = std::env::temp_dir().join(format!("quarb-duckdb-nan-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("nan.duckdb");
    {
        let db = duckdb::Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE readings (id INTEGER PRIMARY KEY, f DOUBLE, g DOUBLE, r FLOAT,
               d DECIMAL(8,2), w DECIMAL(30,4), n INTEGER, t VARCHAR);
             INSERT INTO readings VALUES
               (1, 1.5, 1.5, 1.5, 1.50, 1.5, 1, 'a'),
               (2, 'NaN'::DOUBLE, 2.5, 'NaN'::FLOAT, 2.25, 2.25, 2, 'b'),
               (3, 'Infinity'::DOUBLE, NULL, 0.5, 9.99, 9.99, NULL, 'c');
             CREATE TABLE loose (id INTEGER, n INTEGER);",
        )
        .unwrap();
    }
    let door = quarb_duckdb::PlanDoor::open(&path).unwrap();
    let columns = ["f", "g", "r", "d", "w", "n"];
    let numeric = |facts: &[(String, bool, bool, bool)]| {
        columns.map(|c| facts.iter().find(|f| f.0 == c).unwrap().1)
    };
    // the type's word
    assert_eq!(
        numeric(&door.column_catalog(&["readings"]).unwrap()),
        [true; 6]
    );
    // asked of the columns a plan takes for numbers
    let asked: Vec<String> = columns.iter().map(|c| c.to_string()).collect();
    assert_eq!(
        numeric(&door.column_catalog_asked(&["readings"], &asked).unwrap()),
        [false, true, false, true, true, true]
    );
    // a column the plan does not take for a number is not asked of
    assert_eq!(
        numeric(
            &door
                .column_catalog_asked(&["readings"], &["g".to_string()])
                .unwrap()
        ),
        [true; 6]
    );
    let key = |table: &str, column: &str| door.top_rows_key(table, Some(column)).unwrap();
    let id = || "\"id\"".to_string();
    assert_eq!(key("readings", "n"), Some((id(), None)));
    assert_eq!(key("readings", "f"), Some((id(), Some("isnan({})"))));
    assert_eq!(key("readings", "r"), Some((id(), Some("isnan({})"))));
    assert_eq!(key("readings", "d"), Some((id(), None)));
    // a decimal of more digits than a float holds, a text, a column
    // the table lacks, a table with no key
    assert_eq!(key("readings", "w"), None);
    assert_eq!(key("readings", "t"), None);
    assert_eq!(key("readings", "nosuch"), None);
    assert_eq!(key("loose", "n"), None);
    // for a cut of the first rows: the key alone
    assert_eq!(
        door.top_rows_key("readings", None).unwrap(),
        Some((id(), None))
    );
    assert_eq!(door.top_rows_key("loose", None).unwrap(), None);
    // no column of these tables refers to another
    assert_eq!(door.reference_target("readings", "n").unwrap(), None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a column refers to, for a plan that follows the reference in
/// its statement: the far table and its key, by the catalog's one
/// declared key.
#[test]
fn the_door_names_what_a_column_refers_to() {
    let dir = std::env::temp_dir().join(format!("quarb-duckdb-ref-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("lib.duckdb");
    {
        let db = duckdb::Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE authors (id INTEGER PRIMARY KEY, name VARCHAR, code VARCHAR UNIQUE);
             CREATE TABLE books (id INTEGER PRIMARY KEY, title VARCHAR,
               author_id INTEGER REFERENCES authors(id),
               code VARCHAR REFERENCES authors(code));",
        )
        .unwrap();
    }
    let door = quarb_duckdb::PlanDoor::open(&path).unwrap();
    let target = |table: &str, column: &str| door.reference_target(table, column).unwrap();
    let to = |table: &str, key: &str| Some((table.to_string(), key.to_string()));
    assert_eq!(target("books", "author_id"), to("authors", "id"));
    assert_eq!(target("books", "code"), to("authors", "code"));
    assert_eq!(target("books", "title"), None);
    assert_eq!(target("books", "nosuch"), None);
    assert_eq!(target("nosuch", "author_id"), None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The door of a session's line, beside the adapter that stands,
/// answers what it is asked of the catalog from what the adapter read
/// at the mount (the user's ruling of 2026-12-23, L119): the tables'
/// specs, their columns' types, their unique keys. For a database
/// that is as it was read, the answers are a one-shot run's door's:
/// the column types a plan is held against, the forms of its float
/// sums, the order of its rows, and whether a first-witness join is
/// bound by a unique key.
#[test]
fn a_door_beside_the_adapter_answers_from_the_catalog_it_read() {
    let dir = std::env::temp_dir().join(format!("quarb-duckdb-held-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.duckdb");
    let _ = std::fs::remove_file(&path);
    {
        let conn = duckdb::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE codes (id INTEGER PRIMARY KEY, code INTEGER UNIQUE, part INTEGER,
               pair_a INTEGER, pair_b INTEGER, UNIQUE (pair_a, pair_b));
             INSERT INTO codes VALUES (1,10,1,1,1), (2,20,2,1,2), (3,30,NULL,2,1), (4,NULL,3,2,2);
             CREATE TABLE items (id INTEGER PRIMARY KEY, code INTEGER, part INTEGER, a INTEGER,
               b INTEGER, x DOUBLE, f FLOAT, label VARCHAR);
             INSERT INTO items VALUES (1,10,1,1,1,1.5,0.5,'one'), (2,20,2,1,2,2.25,1.5,'two'),
               (3,20,9,2,1,0.1,2.5,'three'), (4,NULL,3,9,9,0.2,3.5,'four'),
               (5,30,NULL,2,2,0.3,4.5,'five'), (6,99,1,1,1,1e10,5.5,'six');",
        )
        .unwrap();
    }
    let adapter = DuckdbAdapter::open(&path).unwrap();
    adapter.hold_catalog().unwrap();
    for q in [
        "/items/*[::part > 1]::label",
        "/items/*::x @| sum",
        "/items/*::f @| mean",
        "/items/* @| sort_by(::x) @| [..2] | ::label",
        "/items/* <=> /codes/*[::id = $$0::id] | %(i = ::id; c = $$1::id)",
        "/items/* <=> /codes/*[::code = $$0::code] | %(i = ::id; c = $$1::id)",
        "/items/* <=> /codes/*[::pair_a = $$0::a && ::pair_b = $$0::b] | %(i = ::id; c = $$1::id)",
        // (declined by both: no unique key binds the joined table)
        "/items/* <=> /codes/*[::part = $$0::part] | %(i = ::id; c = $$1::id)",
        "/codes/* <=> /items/*[::code = $$0::code] | %(c = ::id; i = $$1::id)",
    ] {
        let plan = quarb_sql::pushdown(q, None).unwrap_or_else(|| panic!("expected a plan: {q}"));
        let tables: Vec<&str> = plan.tables.iter().map(String::as_str).collect();
        let numeric = plan.column_types.asked();
        let join = plan
            .join_left
            .as_ref()
            .map(|(t, c)| (t.as_str(), c.as_slice()));
        let sums: Vec<quarb_relational::FloatSum<'_>> = plan
            .sums
            .iter()
            .map(|s| quarb_relational::FloatSum {
                mean: s.mean,
                table: &s.table,
                column: &s.column,
                column_sql: &s.column_sql,
                order: s
                    .order
                    .iter()
                    .map(|(t, n)| (t.as_str(), n.as_str()))
                    .collect(),
            })
            .collect();
        // what a door answers a plan, each as its text
        let asked = |door: &quarb_duckdb::PlanDoor| {
            format!(
                "{:?}\n{:?}\n{:?}\n{:?}",
                door.column_catalog(&tables).unwrap(),
                door.column_catalog_asked(&tables, &numeric).unwrap(),
                door.float_sum_forms(&sums).unwrap(),
                door.raw_query(&plan.sql, &order_of(&plan), join)
                    .map_err(|e| e.to_string()),
            )
        };
        let own = asked(&quarb_duckdb::PlanDoor::open(&path).unwrap());
        assert_eq!(asked(&adapter.door().unwrap()), own, "{q}");
    }
    let door = adapter.door().unwrap();
    let own = quarb_duckdb::PlanDoor::open(&path).unwrap();
    for table in ["codes", "items", "nosuch"] {
        assert_eq!(
            door.columns_listed(table).unwrap(),
            own.columns_listed(table).unwrap(),
            "{table}"
        );
        // (the database asked itself lists what both catalogs list)
        assert_eq!(
            door.columns_now(table).unwrap(),
            own.columns_listed(table).unwrap(),
            "{table}"
        );
        assert_eq!(
            door.top_rows_key(table, Some("x")).unwrap(),
            own.top_rows_key(table, Some("x")).unwrap(),
            "{table}"
        );
    }
    drop((door, own, adapter));
    let _ = std::fs::remove_dir_all(&dir);
}
