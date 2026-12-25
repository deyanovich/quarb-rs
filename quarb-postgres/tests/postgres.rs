//! Live integration tests, gated on a running server: set
//! `QUARB_PG` to a connection string for a database loaded with
//! the music-store fixture (see the SQL cookbook) and run with
//! `cargo test -p quarb-postgres -- --ignored`.

use quarb_postgres::PostgresAdapter;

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

fn adapter() -> PostgresAdapter {
    let config = std::env::var("QUARB_PG").expect("QUARB_PG connection string");
    PostgresAdapter::connect(&config).unwrap()
}

fn values(query: &str) -> Vec<String> {
    let a = adapter();
    match quarb::run(query, &a).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    }
}

#[test]
#[ignore = "needs QUARB_PG pointing at a music-store database"]
fn catalog_and_rows() {
    assert_eq!(values("/tracks:::n-rows"), vec!["7"]);
    assert_eq!(values("/artists/2::name"), vec!["Bartok"]);
    assert_eq!(values("/tracks/*[::price < 1]::title @| count"), vec!["3"]);
}

#[test]
#[ignore = "needs QUARB_PG pointing at a music-store database"]
fn fk_machinery() {
    // the three-way join as a path, over information_schema FKs
    assert_eq!(
        values("/invoices/1::track_id-->::album_id-->::artist_id-->::name"),
        vec!["Holst"]
    );
    // reverse resolution
    assert_eq!(
        values("/artists/2<--(::artist_id)::title"),
        vec!["Mikrokosmos", "Quartets"]
    );
}

/// Whether the fixture declares `tracks.price` a four-byte float
/// (`real`): a fixture loaded by hand may, and the repo's loader
/// declares it double precision. The tests that read the column
/// hold either.
fn price_is_real() -> bool {
    let config = std::env::var("QUARB_PG").expect("QUARB_PG connection string");
    let none = quarb_relational::PlanOrder::default();
    let (_, rows) = quarb_postgres::raw_query(
        &config,
        "SELECT data_type::text FROM information_schema.columns \
         WHERE table_name = 'tracks' AND column_name = 'price'",
        &none,
        None,
    )
    .unwrap();
    matches!(rows.first().and_then(|r| r.first()), Some(quarb::Value::Str(t)) if t == "real")
}

#[test]
#[ignore = "needs QUARB_PG pointing at a music-store database"]
fn sql_shapes() {
    // (the two queries in today's spelling: the fold names its key,
    // the driver is `$$0`, the join binds every witness)
    assert_eq!(
        values(
            "/tracks/* | ::price | .artist(::album_id-->::artist_id-->::name) @|{.artist} sum \
             | .rev | %."
        ),
        // (where the fixture declares `price` a four-byte float it is
        // read as the nearest double, 0.99 as 0.9900000095367432;
        // the repo's loader, `scripts/test-dbs.sh`, declares it
        // double precision, as SQLite's REAL is)
        if price_is_real() {
            vec![
                r#"%(artist = "Holst"; rev = 3.569999933242798)"#,
                r#"%(artist = "Bartok"; rev = 3.569999933242798)"#,
                r#"%(artist = "Satie"; rev = 0.9900000095367432)"#,
            ]
        } else {
            vec![
                r#"%(artist = "Holst"; rev = 3.5700000000000003)"#,
                r#"%(artist = "Bartok"; rev = 3.5700000000000003)"#,
                r#"%(artist = "Satie"; rev = 0.99)"#,
            ]
        }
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
#[ignore = "needs QUARB_PG pointing at a music-store database"]
fn an_every_witness_join_is_pushed_in_the_scans_order() {
    let config = std::env::var("QUARB_PG").expect("QUARB_PG connection string");
    for q in [
        "/artists/* <=>* /albums/*[::artist_id = $$0::id] | %(a = ::name; t = $$1::title)",
        "/albums/* <=>* /tracks/*[::album_id = $$0::id && ::secs > 200] \
         | %(a = ::title; t = $$1::title)",
        "/artists/* <=>*? /albums/*[::artist_id = $$0::id && ::year > 1930] \
         | %(a = ::name; t = $$1::title)",
    ] {
        let plan = quarb_sql::pushdown(q, Some(quarb_sql::Dialect::Postgres)).expect("pushes");
        assert!(plan.order_then.is_some(), "{q}");
        let (_, rows) =
            quarb_postgres::raw_query(&config, &plan.sql, &order_of(&plan), None).unwrap();
        let pushed: Vec<String> = rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join(" | ")
            })
            .collect();
        let a = adapter();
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
#[ignore = "needs QUARB_PG pointing at a music-store database"]
fn text_comparisons_columns_and_arithmetic_answer_as_the_scan() {
    let config = std::env::var("QUARB_PG").expect("QUARB_PG connection string");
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
        // two text columns held equal or unequal: PostgreSQL's
        // equality of two texts is the engine's
        "/tracks/*[::title = ::title]::id",
        "/artists/*[::name != ::country]::id",
        // two numeric columns, and a computed value
        "/tracks/*[::id = ::album_id]::id",
        "/tracks/*[::secs > ::id]::id",
        "/tracks/* | ::secs div 7",
        "/tracks/*[::secs div 60 > 7]::id",
        "/tracks/*[::secs + 1 > 400]::id",
        "/tracks/* | %(::id; m = ::secs div 60)",
    ] {
        let plan = quarb_sql::pushdown(q, Some(quarb_sql::Dialect::Postgres))
            .unwrap_or_else(|| panic!("{q}"));
        let tables: Vec<&str> = plan.tables.iter().map(String::as_str).collect();
        let catalog = quarb_postgres::column_catalog(&config, &tables).unwrap();
        assert_eq!(
            plan.column_types.unmet(&catalog),
            Vec::<String>::new(),
            "{q}"
        );
        let (_, rows) = quarb_postgres::raw_query(&config, &plan.sql, &order_of(&plan), None)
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
        let a = PostgresAdapter::connect(&config).unwrap();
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
    // two text columns in an ordered comparison, a text column
    // computed with: the catalog does not bear the plan out, and the
    // tool scans. PostgreSQL orders two texts by the database's
    // collation, where the engine compares the characters. (The
    // equality of two text columns stood here too until the pair
    // rule of 2026-11-29: PostgreSQL's equality of two texts is
    // exact, and it is pushed above.)
    for q in [
        "/artists/*[::name < ::country]::id",
        "/artists/*[::name >= ::country]::id",
        "/tracks/* | ::title + 1",
    ] {
        let plan = quarb_sql::pushdown(q, Some(quarb_sql::Dialect::Postgres))
            .unwrap_or_else(|| panic!("{q}"));
        let tables: Vec<&str> = plan.tables.iter().map(String::as_str).collect();
        let catalog = quarb_postgres::column_catalog(&config, &tables).unwrap();
        assert!(!plan.column_types.unmet(&catalog).is_empty(), "{q}");
    }
}

/// A plan's float sums in the ordered form (0.71). PostgreSQL adds
/// a float column plainly, under a parallel plan in whatever order
/// its workers return, and the last digits of a sum move from run
/// to run; `sum(x ORDER BY key)` adds in the order the scan reads
/// the rows. A four-byte column (a `price REAL`) is widened first:
/// PostgreSQL would add it in four bytes.
#[test]
#[ignore = "needs QUARB_PG pointing at a music-store database"]
fn a_float_sum_is_asked_in_key_order() {
    let config = std::env::var("QUARB_PG").expect("QUARB_PG connection string");
    let ask = |mean, column| quarb_relational::FloatSum {
        mean,
        table: "tracks",
        column,
        column_sql: column,
        order: vec![("tracks", "tracks")],
    };
    // (the column as the form reads it: widened where it is `real`)
    let price = if price_is_real() {
        "(price)::float8"
    } else {
        "price"
    };
    assert_eq!(
        quarb_postgres::float_sum_forms(
            &config,
            &[ask(false, "price"), ask(true, "price"), ask(false, "secs")]
        )
        .unwrap(),
        [
            Some(format!(r#"sum({price} ORDER BY "tracks"."id")"#)),
            Some(format!(r#"avg({price} ORDER BY "tracks"."id")"#)),
            None,
        ]
    );
    // the ordered sum is the cells added one after another in key
    // order, each read as a double, and the same on every run
    let plan = quarb_sql::pushdown(
        "/tracks/*::price @| sum",
        Some(quarb_sql::Dialect::Postgres),
    )
    .unwrap();
    assert_eq!(plan.sums.len(), 1);
    let sql = plan.sql.replace(
        &plan.sums[0].text,
        &format!(r#"sum({price} ORDER BY "tracks"."id")"#),
    );
    let none = quarb_relational::PlanOrder::default();
    let (_, cells) = quarb_postgres::raw_query(
        &config,
        "SELECT price::float8 FROM tracks ORDER BY id",
        &none,
        None,
    )
    .unwrap();
    let plain: f64 = cells
        .iter()
        .filter_map(|r| match &r[0] {
            quarb::Value::Float(x) => Some(*x),
            _ => None,
        })
        .sum();
    for _ in 0..3 {
        let (_, rows) = quarb_postgres::raw_query(&config, &sql, &order_of(&plan), None).unwrap();
        assert_eq!(rows[0][0], quarb::Value::Float(plain), "{sql}");
    }
}

/// A first-witness join runs as SQL where the catalog shows that its
/// ON binds the joined table by a unique key (0.72: the driver
/// declined every such plan). Each track has one album by the
/// album's primary key; an album has several tracks.
#[test]
#[ignore = "needs QUARB_PG pointing at a music-store database"]
fn a_first_witness_join_is_run_where_a_unique_key_binds() {
    let config = std::env::var("QUARB_PG").expect("QUARB_PG");
    let run = |q: &str| {
        let plan = quarb_sql::pushdown(q, Some(quarb_sql::Dialect::Postgres)).expect("pushes");
        let join = plan
            .join_left
            .as_ref()
            .map(|(t, c)| (t.as_str(), c.as_slice()));
        assert!(join.is_some(), "{q}");
        quarb_postgres::raw_query(&config, &plan.sql, &order_of(&plan), join)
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
/// review of 2026-11-23, adapters R4): the catalog, the forms of
/// the plan's float sums and the
/// statement, asked of the same door in the order the reference tool
/// asks them and plan after plan, are what the functions answer,
/// each of which connects for itself.
#[test]
#[ignore = "needs QUARB_PG pointing at a music-store database"]
fn one_door_answers_a_plans_questions() {
    let config = std::env::var("QUARB_PG").expect("QUARB_PG");
    let door = quarb_postgres::PlanDoor::connect(&config).unwrap();
    for q in [
        "/tracks/*::price @| sum",
        "/tracks/*[::secs > 200]::title",
        "/tracks/* | .k(::album_id) @|{.k} count | .n | %.",
        "/tracks/* <=> /albums/*[::id = $$0::album_id] | %(t = ::title; a = $$1::title)",
        "/tracks/* @| count",
    ] {
        let plan = quarb_sql::pushdown(q, Some(quarb_sql::Dialect::Postgres))
            .unwrap_or_else(|| panic!("{q} is not pushed"));
        let tables: Vec<&str> = plan.tables.iter().map(String::as_str).collect();
        assert_eq!(
            door.column_catalog(&tables).unwrap(),
            quarb_postgres::column_catalog(&config, &tables).unwrap(),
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
            quarb_postgres::float_sum_forms(&config, &sums).unwrap(),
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
        let alone = quarb_postgres::raw_query(&config, &sql, &order_of(&plan), join).unwrap();
        assert_eq!(format!("{asked:?}"), format!("{alone:?}"), "{q}: {sql}");
        assert!(!asked.1.is_empty(), "{q}");
    }
}

/// A bytea cell is a bytes value (spec: Bytes; the user's ruling of
/// 2026-12-03): on the adapter's own fetch and from a pushed
/// statement alike, where it arrived as the letters of its hex form,
/// `\\x8950…`, cast to text. The catalog says such a column does not
/// compare as text, so a text comparison of it stays with the scan.
/// The test makes its own table and drops it.
#[test]
#[ignore = "needs QUARB_PG pointing at a database the test may make a table in"]
fn a_bytea_cell_is_a_bytes_value() {
    let config = std::env::var("QUARB_PG").expect("QUARB_PG connection string");
    let sql = |batch: &str| {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let (client, connection) = tokio_postgres::connect(&config, tokio_postgres::NoTls)
                .await
                .unwrap();
            let held = tokio::spawn(async move {
                let _ = connection.await;
            });
            client.batch_execute(batch).await.unwrap();
            drop(client);
            let _ = held.await;
        });
    };
    sql("DROP TABLE IF EXISTS quarb_covers;
         CREATE TABLE quarb_covers (id integer PRIMARY KEY, title text, image bytea);
         INSERT INTO quarb_covers VALUES
           (1, 'Faust', '\\x89504e470d0a1a0a0000000dfffe0001'),
           (2, 'Candide', '\\xffd8ff'),
           (3, 'Émile', NULL);");
    let ran = std::panic::catch_unwind(|| {
        let a = PostgresAdapter::connect(&config).unwrap();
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
            Some(quarb_sql::Dialect::Postgres),
        )
        .expect("a projection of one column pushes");
        let (_, rows) =
            quarb_postgres::raw_query(&config, &plan.sql, &order_of(&plan), None).unwrap();
        let cells: Vec<String> = rows.iter().map(|r| r[0].to_quarb()).collect();
        assert_eq!(cells, ["[bin 16_B]", "[bin 3_B]"]);
        // and the catalog keeps a text comparison of the column with
        // the scan: it does not compare as text
        let catalog = quarb_postgres::column_catalog(&config, &["quarb_covers"]).unwrap();
        let fact = |name: &str| catalog.iter().find(|c| c.0 == name).cloned().unwrap();
        assert_eq!(fact("title"), ("title".to_string(), false, false, true));
        assert_eq!(fact("image"), ("image".to_string(), false, false, false));
    });
    sql("DROP TABLE IF EXISTS quarb_covers;");
    if let Err(e) = ran {
        std::panic::resume_unwind(e);
    }
}

/// A float that is nan is no number, and PostgreSQL orders one above
/// every number: its `>` holds of it, its descending order begins
/// with it, its MAX answers it. A column that holds one is not
/// numeric to a plan that takes it for a number, where the type
/// alone was taken at its word (`/t/*[::f > 1] | ::f` answered the
/// nan). And the key the rows of a `top` are fetched by: the table's
/// one key column, where the scan reads the command's column as a
/// number, with the test that keeps a nan out of the order. The test
/// makes its own table and drops it.
#[test]
#[ignore = "needs QUARB_PG pointing at a database the test may make a table in"]
fn a_column_holding_a_nan_is_no_number_to_a_plan() {
    let config = std::env::var("QUARB_PG").expect("QUARB_PG connection string");
    let sql = |batch: &str| {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let (client, connection) = tokio_postgres::connect(&config, tokio_postgres::NoTls)
                .await
                .unwrap();
            let held = tokio::spawn(async move {
                let _ = connection.await;
            });
            client.batch_execute(batch).await.unwrap();
            drop(client);
            let _ = held.await;
        });
    };
    sql("DROP TABLE IF EXISTS quarb_nans;
         CREATE TABLE quarb_nans (id integer PRIMARY KEY, f double precision,
           g double precision, r real, d numeric(8,2), e numeric(8,2), n integer, t text);
         INSERT INTO quarb_nans VALUES
           (1, 1.5, 1.5, 1.5, 1.50, 1.50, 1, 'a'),
           (2, 'NaN', 2.5, 'NaN', 'NaN', 2.25, 2, 'b'),
           (3, 'Infinity', NULL, 0.5, 9.99, NULL, NULL, 'c');");
    let ran = std::panic::catch_unwind(|| {
        let columns = ["f", "g", "r", "d", "e", "n"];
        let numeric = |facts: &[(String, bool, bool, bool)]| {
            columns.map(|c| facts.iter().find(|f| f.0 == c).unwrap().1)
        };
        let asked: Vec<String> = columns.iter().map(|c| c.to_string()).collect();
        let id = || "\"id\"".to_string();
        // by the statement over the plan's table, and again by the
        // catalog once the door holds it
        for held in [false, true] {
            let door = quarb_postgres::PlanDoor::connect(&config).unwrap();
            if held {
                door.hold_catalog().unwrap();
            }
            // the type's word
            assert_eq!(
                numeric(&door.column_catalog(&["quarb_nans"]).unwrap()),
                [true; 6]
            );
            // asked of the columns a plan takes for numbers
            assert_eq!(
                numeric(&door.column_catalog_asked(&["quarb_nans"], &asked).unwrap()),
                [false, true, false, false, true, true]
            );
            // a column the plan does not take for a number is not
            // asked of
            assert_eq!(
                numeric(
                    &door
                        .column_catalog_asked(&["quarb_nans"], &["g".to_string()])
                        .unwrap()
                ),
                [true; 6]
            );
            let key = |column: &str| door.top_rows_key("quarb_nans", Some(column)).unwrap();
            assert_eq!(key("n"), Some((id(), None)));
            assert_eq!(key("f"), Some((id(), Some("{} = 'NaN'"))));
            assert_eq!(key("r"), Some((id(), Some("{} = 'NaN'"))));
            // a decimal is read as its text, which the command
            // orders as a text
            assert_eq!(key("d"), None);
            assert_eq!(key("t"), None);
            assert_eq!(key("nosuch"), None);
            assert_eq!(door.top_rows_key("nosuch", Some("n")).unwrap(), None);
            // for a cut of the first rows: the key alone
            assert_eq!(
                door.top_rows_key("quarb_nans", None).unwrap(),
                Some((id(), None))
            );
            assert_eq!(door.top_rows_key("nosuch", None).unwrap(), None);
        }
    });
    sql("DROP TABLE IF EXISTS quarb_nans;");
    if let Err(e) = ran {
        std::panic::resume_unwind(e);
    }
}

/// What a column refers to, for a plan that follows the reference in
/// its statement: the far table and its key, by the catalog's one
/// declared key.
#[test]
#[ignore = "needs QUARB_PG pointing at a music database"]
fn the_door_names_what_a_column_refers_to() {
    let config = std::env::var("QUARB_PG").expect("QUARB_PG");
    let door = quarb_postgres::PlanDoor::connect(&config).unwrap();
    let target = |table: &str, column: &str| door.reference_target(table, column).unwrap();
    let to = |table: &str, key: &str| Some((table.to_string(), key.to_string()));
    assert_eq!(target("tracks", "album_id"), to("albums", "id"));
    assert_eq!(target("albums", "artist_id"), to("artists", "id"));
    assert_eq!(target("invoices", "track_id"), to("tracks", "id"));
    assert_eq!(target("tracks", "title"), None);
    assert_eq!(target("tracks", "nosuch"), None);
    assert_eq!(target("nosuch", "album_id"), None);
}
