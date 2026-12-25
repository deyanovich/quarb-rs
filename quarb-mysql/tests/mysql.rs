//! Live integration tests, gated on a running server: set
//! `QUARB_MYSQL` to a `mysql://` URL for a database loaded with
//! the music-store fixture (see the SQL cookbook) and run with
//! `cargo test -p quarb-mysql -- --ignored`.

use quarb_mysql::MysqlAdapter;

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

fn values(query: &str) -> Vec<String> {
    let config = std::env::var("QUARB_MYSQL").expect("QUARB_MYSQL connection URL");
    let a = MysqlAdapter::connect(&config).unwrap();
    match quarb::run(query, &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    }
}

#[test]
#[ignore = "needs QUARB_MYSQL pointing at a music-store database"]
fn catalog_rows_and_lazy() {
    assert_eq!(values("/tracks:::n-rows"), vec!["7"]);
    assert_eq!(values("/artists/2::name"), vec!["Bartok"]);
    assert_eq!(values("/tracks/*[::price < 1]::title @| count"), vec!["3"]);
}

#[test]
#[ignore = "needs QUARB_MYSQL pointing at a music-store database"]
fn fk_machinery() {
    assert_eq!(
        values("/invoices/1::track_id-->::album_id-->::artist_id-->::name"),
        vec!["Holst"]
    );
    assert_eq!(
        values("/artists/2<--(::artist_id)::title"),
        vec!["Mikrokosmos", "Quartets"]
    );
}

#[test]
#[ignore = "needs QUARB_MYSQL pointing at a music-store database"]
fn sql_shapes() {
    // (the two queries in today's spelling: the fold names its key,
    // the driver is `$$0`, the join binds every witness)
    assert_eq!(
        values(
            "/tracks/* | ::price | .artist(::album_id-->::artist_id-->::name) @|{.artist} sum \
             | .rev | %."
        ),
        vec![
            r#"%(artist = "Holst"; rev = 3.5700000000000003)"#,
            r#"%(artist = "Bartok"; rev = 3.5700000000000003)"#,
            r#"%(artist = "Satie"; rev = 0.99)"#
        ]
    );
    assert_eq!(
        values(
            "/albums/* <=>* /tracks/*[::album_id = $$0::id && ::secs > 400] \
             | %(album = ::title; title = $$1::title)"
        ),
        vec![
            r#"%(album = "The Planets"; title = "Mars")"#,
            r#"%(album = "The Planets"; title = "Venus")"#,
            r#"%(album = "The Planets"; title = "Jupiter")"#,
            r#"%(album = "Quartets"; title = "Quartet No.4")"#
        ]
    );
}

/// An every-witness plan (`<=>*`, `<=>*?`) is pushed here from 0.69:
/// the rows of one driver in the joined table's own order, after the
/// driver's, both by their primary keys. The plan answers what the
/// engine's own evaluation answers, row for row.
#[test]
#[ignore = "needs QUARB_MYSQL pointing at a music-store database"]
fn an_every_witness_join_is_pushed_in_the_scans_order() {
    let config = std::env::var("QUARB_MYSQL").expect("QUARB_MYSQL connection URL");
    for q in [
        "/artists/* <=>* /albums/*[::artist_id = $$0::id] | %(a = ::name; t = $$1::title)",
        "/albums/* <=>* /tracks/*[::album_id = $$0::id && ::secs > 200] \
         | %(a = ::title; t = $$1::title)",
        "/artists/* <=>*? /albums/*[::artist_id = $$0::id && ::year > 1930] \
         | %(a = ::name; t = $$1::title)",
    ] {
        let plan = quarb_sql::pushdown(q, Some(quarb_sql::Dialect::MySql)).expect("pushes");
        assert!(plan.order_then.is_some(), "{q}");
        let (_, rows) = quarb_mysql::raw_query(&config, &plan.sql, &order_of(&plan), None).unwrap();
        let pushed: Vec<String> = rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join(" | ")
            })
            .collect();
        let a = MysqlAdapter::connect(&config).unwrap();
        let scanned: Vec<String> = match quarb::run(q, &a).unwrap() {
            quarb::QueryResult::Values(vs) => vs
                .iter()
                .map(|v| match v {
                    quarb::Value::Record(fields) => fields
                        .iter()
                        .map(|(_, v)| v.to_string())
                        .collect::<Vec<_>>()
                        .join(" | "),
                    other => other.to_string(),
                })
                .collect(),
            quarb::QueryResult::Nodes(_) => panic!("expected values"),
        };
        assert!(pushed.len() >= 3, "{q}: {pushed:?}");
        assert_eq!(pushed, scanned, "{q}");
    }
}

/// A whole plan answers as the scan does where it compares text,
/// compares two columns or computes (0.71): the engine compares the
/// characters of two texts and the values of two columns, and
/// divides truly, where the database compares under a collation and
/// by its types. Each plan here is one the catalog bears out; its
/// rows are the scan's.
#[test]
#[ignore = "needs QUARB_MYSQL pointing at a music-store database"]
fn text_comparisons_columns_and_arithmetic_answer_as_the_scan() {
    let config = std::env::var("QUARB_MYSQL").expect("QUARB_MYSQL connection URL");
    for q in [
        // no artist is spelled in small letters: a collation that
        // folds case answered Holst
        "/artists/*[::name = 'holst']::id",
        "/artists/*[::name = 'Holst']::id",
        "/artists/*[::name != 'holst']::id",
        "/artists/*[::name >= 'a']::id",
        "/artists/*[::name < 'M']::id",
        "/artists/*['M' > ::name]::id",
        "/artists/*[::country = 'uk'] @| count",
        "/tracks/*[::title = 'mars']::id",
        "/tracks/*[::title != 'Mars' && ::secs > 100]::id",
        // two numeric columns, and a computed value
        "/tracks/*[::id = ::album_id]::id",
        "/tracks/*[::secs > ::id]::id",
        "/tracks/* | ::secs div 7",
        "/tracks/*[::secs div 60 > 7]::id",
        "/tracks/*[::secs + 1 > 400]::id",
        "/tracks/* | %(::id; m = ::secs div 60)",
    ] {
        let plan = quarb_sql::pushdown(q, Some(quarb_sql::Dialect::MySql))
            .unwrap_or_else(|| panic!("{q}"));
        let tables: Vec<&str> = plan.tables.iter().map(String::as_str).collect();
        let catalog = quarb_mysql::column_catalog(&config, &tables).unwrap();
        assert_eq!(
            plan.column_types.unmet(&catalog),
            Vec::<String>::new(),
            "{q}"
        );
        let (_, rows) = quarb_mysql::raw_query(&config, &plan.sql, &order_of(&plan), None)
            .unwrap_or_else(|e| panic!("{q}: {e}: {}", plan.sql));
        let pushed: Vec<String> = rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join(" | ")
            })
            .collect();
        let a = MysqlAdapter::connect(&config).unwrap();
        let scanned: Vec<String> = match quarb::run(q, &a).unwrap() {
            quarb::QueryResult::Values(vs) => vs
                .iter()
                .map(|v| match v {
                    quarb::Value::Record(fields) => fields
                        .iter()
                        .map(|(_, v)| v.to_string())
                        .collect::<Vec<_>>()
                        .join(" | "),
                    other => other.to_string(),
                })
                .collect(),
            quarb::QueryResult::Nodes(_) => panic!("expected values"),
        };
        assert_eq!(pushed, scanned, "{q}: {}", plan.sql);
    }
    // two text columns compared, a text column computed with: the
    // catalog does not bear the plan out, and the tool scans
    for q in [
        "/tracks/*[::title = ::title]::id",
        "/artists/*[::name < ::country]::id",
        "/tracks/* | ::title + 1",
    ] {
        let plan = quarb_sql::pushdown(q, Some(quarb_sql::Dialect::MySql))
            .unwrap_or_else(|| panic!("{q}"));
        let tables: Vec<&str> = plan.tables.iter().map(String::as_str).collect();
        let catalog = quarb_mysql::column_catalog(&config, &tables).unwrap();
        assert!(!plan.column_types.unmet(&catalog).is_empty(), "{q}");
    }
}

/// A first-witness join runs as SQL where the catalog shows that its
/// ON binds the joined table by a unique key (0.72: the driver
/// declined every such plan). Each track has one album by the
/// album's primary key; an album has several tracks.
#[test]
#[ignore = "needs QUARB_MYSQL pointing at a music-store database"]
fn a_first_witness_join_is_run_where_a_unique_key_binds() {
    let config = std::env::var("QUARB_MYSQL").expect("QUARB_MYSQL");
    let run = |q: &str| {
        let plan = quarb_sql::pushdown(q, Some(quarb_sql::Dialect::MySql)).expect("pushes");
        let join = plan
            .join_left
            .as_ref()
            .map(|(t, c)| (t.as_str(), c.as_slice()));
        assert!(join.is_some(), "{q}");
        quarb_mysql::raw_query(&config, &plan.sql, &order_of(&plan), join)
    };
    let (_, rows) =
        run("/tracks/* <=> /albums/*[::id = $$0::album_id] | %(t = ::id; a = $$1::id)").unwrap();
    assert_eq!(rows.len(), 7);
    let refusal = run("/albums/* <=> /tracks/*[::album_id = $$0::id] | %(a = ::id; t = $$1::id)")
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(
        refusal.contains("join ON does not bind tracks by a unique key"),
        "{refusal}"
    );
}

/// One door answers a plan's questions over one connection (the
/// review of 2026-11-23, adapters R4): the catalog, the
/// statement, asked of the same door in the order the reference tool
/// asks them and plan after plan, are what the functions answer,
/// each of which connects for itself.
#[test]
#[ignore = "needs QUARB_MYSQL pointing at a music-store database"]
fn one_door_answers_a_plans_questions() {
    let config = std::env::var("QUARB_MYSQL").expect("QUARB_MYSQL");
    let door = quarb_mysql::PlanDoor::connect(&config).unwrap();
    for q in [
        "/tracks/*::price @| sum",
        "/tracks/*[::secs > 200]::title",
        "/tracks/* | .k(::album_id) @|{.k} count | .n | %.",
        "/tracks/* <=> /albums/*[::id = $$0::album_id] | %(t = ::title; a = $$1::title)",
        "/tracks/* @| count",
    ] {
        let plan = quarb_sql::pushdown(q, Some(quarb_sql::Dialect::MySql))
            .unwrap_or_else(|| panic!("{q} is not pushed"));
        let tables: Vec<&str> = plan.tables.iter().map(String::as_str).collect();
        assert_eq!(
            door.column_catalog(&tables).unwrap(),
            quarb_mysql::column_catalog(&config, &tables).unwrap(),
            "{q}"
        );
        let sql = plan.sql.clone();
        let join = plan
            .join_left
            .as_ref()
            .map(|(t, c)| (t.as_str(), c.as_slice()));
        let asked = door.raw_query(&sql, &order_of(&plan), join).unwrap();
        let alone = quarb_mysql::raw_query(&config, &sql, &order_of(&plan), join).unwrap();
        assert_eq!(format!("{asked:?}"), format!("{alone:?}"), "{q}: {sql}");
        assert!(!asked.1.is_empty(), "{q}");
    }
}

/// A pushed SUM over an integer column is run and answers the scan's
/// integer: MySQL hands it back as a DECIMAL, which no probe of the
/// door's took, so the plan was made and then the scan answered.
/// A mean keeps the refusal: AVG of integers is a DECIMAL cut at
/// four places.
#[test]
#[ignore = "needs QUARB_MYSQL pointing at a music-store database"]
fn an_integer_sum_is_run() {
    let config = std::env::var("QUARB_MYSQL").expect("QUARB_MYSQL");
    let none = quarb_relational::PlanOrder::default();
    let plan = quarb_sql::pushdown("/tracks/*::secs @| sum", Some(quarb_sql::Dialect::MySql))
        .expect("the sum is pushed");
    let (_, rows) = quarb_mysql::raw_query(&config, &plan.sql, &none, None).unwrap();
    let adapter = quarb_mysql::MysqlAdapter::connect(&config).unwrap();
    let scanned = match quarb::run("/tracks/*::secs @| sum", &adapter).unwrap() {
        quarb::QueryResult::Values(vs) => vs[0].to_string(),
        quarb::QueryResult::Nodes(_) => panic!("a value"),
    };
    assert_eq!(rows[0][0].to_string(), scanned);
    assert!(
        matches!(rows[0][0], quarb::Value::Int(_)),
        "{:?}",
        rows[0][0]
    );
    let mean = quarb_sql::pushdown("/tracks/*::secs @| mean", Some(quarb_sql::Dialect::MySql))
        .expect("the mean is pushed");
    assert!(quarb_mysql::raw_query(&config, &mean.sql, &none, None).is_err());
}

/// A blob or a binary string is a bytes value (spec: Bytes; the
/// user's ruling of 2026-12-03): on the adapter's own fetch and from
/// a pushed statement alike. It was cast to CHAR with every type the
/// adapter does not read natively, and arrived as whatever text its
/// bytes made. The catalog says such a column does not compare as
/// text, so a text comparison of it stays with the scan. The test
/// makes its own table and drops it.
#[test]
#[ignore = "needs QUARB_MYSQL pointing at a database the test may make a table in"]
fn a_blob_cell_is_a_bytes_value() {
    let config = std::env::var("QUARB_MYSQL").expect("QUARB_MYSQL connection URL");
    let sql = |statements: &[&str]| {
        use sqlx::ConnectOptions as _;
        use std::str::FromStr as _;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let mut conn = sqlx::mysql::MySqlConnectOptions::from_str(&config)
                .unwrap()
                .connect()
                .await
                .unwrap();
            for s in statements {
                sqlx::query(s).execute(&mut conn).await.unwrap();
            }
        });
    };
    sql(&[
        "DROP TABLE IF EXISTS quarb_covers",
        "CREATE TABLE quarb_covers (id INT PRIMARY KEY, title VARCHAR(40), \
         image BLOB, seal VARBINARY(8), thumb TINYBLOB)",
        "INSERT INTO quarb_covers VALUES \
         (1, 'Faust', x'89504e470d0a1a0a0000000dfffe0001', x'cafe', x'00'), \
         (2, 'Candide', x'ffd8ff', x'00ff', NULL), \
         (3, 'Emile', NULL, NULL, NULL)",
    ]);
    let ran = std::panic::catch_unwind(|| {
        let a = MysqlAdapter::connect(&config).unwrap();
        let on = |query: &str| -> Vec<String> {
            match quarb::run(query, &a).unwrap() {
                quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_quarb()).collect(),
                quarb::QueryResult::Nodes(_) => panic!("expected values"),
            }
        };
        assert_eq!(
            on("/quarb_covers/* | ::image"),
            ["[bin 16_B]", "[bin 3_B]", "null"]
        );
        assert_eq!(
            on("/quarb_covers/* | ::image | type"),
            [r#""bytes""#, r#""bytes""#, r#""null""#]
        );
        assert_eq!(on("/quarb_covers/* | ::image | bc"), ["16", "3", "null"]);
        assert_eq!(
            on("/quarb_covers/1 | ::image | hex"),
            [r#""89504e470d0a1a0a0000000dfffe0001""#]
        );
        // a binary string and the smallest blob, the same
        assert_eq!(
            on("/quarb_covers/* | ::seal"),
            ["[bin 2_B]", "[bin 2_B]", "null"]
        );
        assert_eq!(on("/quarb_covers/1 | ::seal | hex"), [r#""cafe""#]);
        assert_eq!(on("/quarb_covers/1 | ::thumb"), ["[bin 1_B]"]);
        assert_eq!(
            on("/quarb_covers/*[::image = ^/quarb_covers/2::image]::title"),
            [r#""Candide""#]
        );
        // bytes take no part in a test of a text
        assert_eq!(
            on("/quarb_covers/*[::image *= \"PNG\"]::title @| count"),
            ["0"]
        );
        // a pushed statement hands the same bytes over
        let plan = quarb_sql::pushdown(
            "/quarb_covers/*[::id < 3]::image",
            Some(quarb_sql::Dialect::MySql),
        )
        .expect("a projection of one column pushes");
        let (_, rows) = quarb_mysql::raw_query(&config, &plan.sql, &order_of(&plan), None).unwrap();
        let cells: Vec<String> = rows.iter().map(|r| r[0].to_quarb()).collect();
        assert_eq!(cells, ["[bin 16_B]", "[bin 3_B]"]);
        // and the catalog keeps a text comparison of the column with
        // the scan: it does not compare as text
        let catalog = quarb_mysql::column_catalog(&config, &["quarb_covers"]).unwrap();
        let fact = |name: &str| catalog.iter().find(|c| c.0 == name).cloned().unwrap();
        assert_eq!(fact("title"), ("title".to_string(), false, false, true));
        assert_eq!(fact("image"), ("image".to_string(), false, false, false));
        assert_eq!(fact("seal"), ("seal".to_string(), false, false, false));
        assert_eq!(fact("thumb"), ("thumb".to_string(), false, false, false));
    });
    sql(&["DROP TABLE IF EXISTS quarb_covers"]);
    if let Err(e) = ran {
        std::panic::resume_unwind(e);
    }
}

/// The key the rows of a `top` are fetched by: the table's one key
/// column, where the scan reads the command's column as a number.
#[test]
#[ignore = "needs QUARB_MYSQL pointing at a music database"]
fn the_rows_of_a_top_are_fetched_by_the_key() {
    let config = std::env::var("QUARB_MYSQL").expect("QUARB_MYSQL connection URL");
    let door = quarb_mysql::PlanDoor::connect(&config).unwrap();
    let key = |table: &str, column: &str| door.top_rows_key(table, Some(column)).unwrap();
    assert_eq!(key("tracks", "secs"), Some(("`id`".to_string(), None)));
    assert_eq!(key("tracks", "price"), Some(("`id`".to_string(), None)));
    assert_eq!(key("tracks", "title"), None);
    assert_eq!(key("tracks", "nosuch"), None);
    assert_eq!(key("nosuch", "secs"), None);
    // for a cut of the first rows: the key alone
    assert_eq!(
        door.top_rows_key("tracks", None).unwrap(),
        Some(("`id`".to_string(), None))
    );
}

/// What a column refers to, for a plan that follows the reference in
/// its statement: the far table and its key, by the catalog's one
/// declared key.
#[test]
#[ignore = "needs QUARB_MYSQL pointing at a music database"]
fn the_door_names_what_a_column_refers_to() {
    let config = std::env::var("QUARB_MYSQL").expect("QUARB_MYSQL");
    let door = quarb_mysql::PlanDoor::connect(&config).unwrap();
    let target = |table: &str, column: &str| door.reference_target(table, column).unwrap();
    let to = |table: &str, key: &str| Some((table.to_string(), key.to_string()));
    assert_eq!(target("tracks", "album_id"), to("albums", "id"));
    assert_eq!(target("albums", "artist_id"), to("artists", "id"));
    assert_eq!(target("invoices", "track_id"), to("tracks", "id"));
    assert_eq!(target("tracks", "title"), None);
    assert_eq!(target("tracks", "nosuch"), None);
    assert_eq!(target("nosuch", "album_id"), None);
}
