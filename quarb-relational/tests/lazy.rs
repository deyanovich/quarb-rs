//! The loading model: catalog eager, rows lazy — a table
//! materializes on first touch, exactly once, and untouched tables
//! are never fetched.

use quarb::Value;
use quarb_relational::{RelationalModel, RowSpec, TableSpec};
use std::cell::RefCell;
use std::rc::Rc;

fn spec(name: &str, columns: &[&str], pk: Option<usize>, fks: &[(usize, &str)]) -> TableSpec {
    TableSpec {
        name: name.to_string(),
        columns: columns.iter().map(|c| c.to_string()).collect(),
        pk,
        key: pk.into_iter().collect(),
        fks: fks
            .iter()
            .map(|(c, t)| (*c, t.to_string(), String::new()))
            .collect(),
        json_columns: Vec::new(),
        column_types: Vec::new(),
        stored: None,
    }
}

/// A two-table model whose fetcher counts its calls.
fn counting_model() -> (RelationalModel, Rc<RefCell<Vec<String>>>) {
    let fetched = Rc::new(RefCell::new(Vec::new()));
    let log = fetched.clone();
    let model = RelationalModel::lazy(
        vec![
            spec("users", &["id", "name"], Some(0), &[]),
            spec(
                "orders",
                &["id", "user_id", "amt"],
                Some(0),
                &[(1, "users")],
            ),
        ],
        Box::new(move |_, spec| {
            log.borrow_mut().push(spec.name.clone());
            Ok(match spec.name.as_str() {
                "users" => vec![
                    RowSpec {
                        rowid: Some(1),
                        values: vec![Value::Int(1), Value::Str("Ada".into())],
                    },
                    RowSpec {
                        rowid: Some(2),
                        values: vec![Value::Int(2), Value::Str("Bo".into())],
                    },
                ],
                _ => vec![RowSpec {
                    rowid: Some(1),
                    values: vec![Value::Int(10), Value::Int(2), Value::Int(99)],
                }],
            })
        }),
    );
    (model, fetched)
}

fn values(model: &RelationalModel, query: &str) -> Vec<String> {
    match quarb::run(query, model).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    }
}

/// A whole read that fails refuses its run and leaves the table
/// unread: the next run of the session reads it. (The failed read's
/// empty answer was kept as the table, and the next run answered a
/// table with no row, with no word said.) And the run that stands
/// refused asks the source no second time.
#[test]
fn a_failed_whole_read_is_no_table() {
    let calls = Rc::new(RefCell::new(0));
    let n = calls.clone();
    let model = RelationalModel::lazy(
        vec![spec("users", &["id", "name"], Some(0), &[])],
        Box::new(move |_, _| {
            *n.borrow_mut() += 1;
            if *n.borrow() == 1 {
                return Err("the connection timed out".to_string());
            }
            Ok(vec![RowSpec {
                rowid: Some(1),
                values: vec![Value::Int(1), Value::Str("Ada".into())],
            }])
        }),
    );
    let refused = quarb::run("/users/*::name", &model)
        .expect_err("a failed read")
        .to_string();
    assert!(refused.contains("loading table 'users'"), "{refused}");
    assert_eq!(*calls.borrow(), 1);
    assert_eq!(values(&model, "/users/*::name"), vec!["Ada"]);
    assert_eq!(*calls.borrow(), 2);
}

#[test]
fn only_touched_tables_load() {
    let (model, fetched) = counting_model();
    // listing tables touches nothing
    assert_eq!(values(&model, "/*:::loaded"), vec!["false", "false"]);
    assert!(fetched.borrow().is_empty());
    // querying users loads users only
    assert_eq!(values(&model, "/users/1::name"), vec!["Ada"]);
    assert_eq!(*fetched.borrow(), vec!["users"]);
    assert_eq!(values(&model, "/users:::loaded"), vec!["true"]);
    assert_eq!(values(&model, "/orders:::loaded"), vec!["false"]);
    // ... and only once, however often it is read
    let _ = values(&model, "/users/*::name @| count");
    assert_eq!(*fetched.borrow(), vec!["users"]);
}

#[test]
fn resolution_pulls_the_target() {
    let (model, fetched) = counting_model();
    // the FK step from orders loads orders, then users on resolve
    assert_eq!(values(&model, "/orders/10::user_id-->::name"), vec!["Bo"]);
    assert_eq!(*fetched.borrow(), vec!["orders", "users"]);
}

#[test]
fn eager_build_never_fetches() {
    let model = RelationalModel::build(vec![(
        spec("t", &["id"], Some(0), &[]),
        vec![RowSpec {
            rowid: Some(1),
            values: vec![Value::Int(7)],
        }],
    )]);
    assert_eq!(values(&model, "/t:::loaded"), vec!["true"]);
    assert_eq!(values(&model, "/t/7::id"), vec!["7"]);
}

/// A table over given rows, read whole by the vector or by the
/// stream, with or without a keyed read.
fn table_of(
    rows: Vec<(Option<i64>, Vec<Value>)>,
    pk: Option<usize>,
    streamed: bool,
) -> RelationalModel {
    let rows = Rc::new(rows);
    let give = |rows: &[(Option<i64>, Vec<Value>)]| -> Vec<RowSpec> {
        rows.iter()
            .map(|(rowid, values)| RowSpec {
                rowid: *rowid,
                values: values.clone(),
            })
            .collect()
    };
    let (whole, one) = (rows.clone(), rows.clone());
    let model = RelationalModel::lazy(
        vec![spec("t", &["k", "v"], pk, &[])],
        Box::new(move |_, _| Ok(give(&whole))),
    );
    if !streamed {
        return model;
    }
    model.with_row_stream(Box::new(move |_, _, sink| {
        for r in give(&one) {
            sink(r);
        }
        Ok(())
    }))
}

/// The rows of a table are found by their names whatever order the
/// names come in and whatever they are: whole numbers that rise (a
/// search of the rows, with no table of names), numbers out of
/// order, texts, a text that writes a number, and a name two rows
/// share. The vector and the stream answer alike.
#[test]
fn a_row_is_found_by_its_name_in_every_order() {
    let int = Value::Int;
    let text = |s: &str| Value::Str(s.to_string());
    for streamed in [false, true] {
        // rising numbers
        let rising: Vec<_> = (1..=9)
            .map(|i| (Some(i), vec![int(i * 10), int(i)]))
            .collect();
        let m = table_of(rising, Some(0), streamed);
        assert_eq!(values(&m, "/t/* @| count"), ["9"], "{streamed}");
        assert_eq!(values(&m, "/t/30::v"), ["3"]);
        assert_eq!(values(&m, "/t/90::v"), ["9"]);
        assert!(values(&m, "/t/35::v").is_empty());
        assert!(values(&m, "/t/030::v").is_empty());
        assert_eq!(
            values(&m, "/t/* | :name @| join(\" \")"),
            ["10 20 30 40 50 60 70 80 90"]
        );
        // numbers out of order: the table's own order is kept
        let scattered = vec![
            (Some(1), vec![int(30), int(1)]),
            (Some(2), vec![int(10), int(2)]),
            (Some(3), vec![int(20), int(3)]),
        ];
        let m = table_of(scattered, Some(0), streamed);
        assert_eq!(values(&m, "/t/10::v"), ["2"], "{streamed}");
        assert_eq!(values(&m, "/t/30::v"), ["1"]);
        assert_eq!(values(&m, "/t/* | :name @| join(\" \")"), ["30 10 20"]);
        // texts, one of them writing a number, and a number after
        let mixed = vec![
            (Some(1), vec![text("emma"), int(1)]),
            (Some(2), vec![text("7"), int(2)]),
            (Some(3), vec![int(8), int(3)]),
            (Some(4), vec![text("007"), int(4)]),
        ];
        let m = table_of(mixed, Some(0), streamed);
        assert_eq!(values(&m, "/t/emma::v"), ["1"], "{streamed}");
        assert_eq!(values(&m, "/t/7::v"), ["2"]);
        assert_eq!(values(&m, "/t/8::v"), ["3"]);
        assert_eq!(values(&m, r#"/t/"007"::v"#), ["4"]);
        // a name two rows share: both answer, each by its ordinal
        let twins = vec![
            (Some(1), vec![int(5), int(1)]),
            (Some(2), vec![int(5), int(2)]),
            (Some(3), vec![int(6), int(3)]),
        ];
        let m = table_of(twins, Some(0), streamed);
        assert_eq!(values(&m, "/t/5::v"), ["1", "2"], "{streamed}");
        assert_eq!(values(&m, "/t/6::v"), ["3"]);
        // no key: the rows go by their row ids
        let by_rowid = vec![
            (Some(4), vec![int(0), int(1)]),
            (Some(9), vec![int(0), int(2)]),
        ];
        let m = table_of(by_rowid, None, streamed);
        assert_eq!(values(&m, "/t/9::v"), ["2"], "{streamed}");
        assert_eq!(values(&m, "/t/* | :name @| join(\" \")"), ["4 9"]);
    }
}

/// A cell is read back as the value the store handed over, whatever
/// its kind, and a null cell is no child of its row.
#[test]
fn a_cell_reads_back_as_it_was_handed_over() {
    let row = vec![(Some(1), vec![Value::Int(1), Value::Null])];
    let m = table_of(row, Some(0), true);
    assert_eq!(values(&m, "/t/1 | :n-children"), ["1"]);
    let kinds = RelationalModel::build(vec![(
        spec("k", &["id", "f", "s", "b", "n", "x"], Some(0), &[]),
        vec![RowSpec {
            rowid: Some(1),
            values: vec![
                Value::Int(1),
                Value::Float(2.5),
                Value::Str("Hamlet".into()),
                Value::Bool(true),
                Value::Null,
                Value::Bytes(std::sync::Arc::from(&b"\x00\x01"[..])),
            ],
        }],
    )]);
    assert_eq!(
        values(&kinds, "/k/1 | %(::id; ::f; ::s; ::b; ::n; ::x) | json"),
        [r#"{"id": 1, "f": 2.5, "s": "Hamlet", "b": true, "n": null, "x": "AAE="}"#]
    );
    assert_eq!(
        values(&kinds, "/k/1/* | :name @| join(\" \")"),
        ["id f s b x"]
    );
}

/// A model over one row source that takes a WHERE, which logs every
/// statement it is asked for: `works` (id, kind, lines), six rows,
/// the rows' `lines` read from `lines` at each statement, so that a
/// test can move the database under the model.
fn standing_model(lines: Rc<RefCell<Vec<i64>>>) -> (RelationalModel, Rc<RefCell<Vec<String>>>) {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let log = asked.clone();
    let kinds = ["epic", "lyric", "lyric", "epic", "lyric", "epic"];
    let model = RelationalModel::lazy_where(
        vec![spec("works", &["id", "kind", "lines"], Some(0), &[])],
        Rc::new(
            move |_: usize, spec: &TableSpec, w: Option<&str>, k: Option<usize>| {
                log.borrow_mut().push(match (w, k) {
                    (Some(w), _) => format!("{} WHERE {w}", spec.name),
                    (None, Some(k)) => format!("{} LIMIT {k}", spec.name),
                    (None, None) => spec.name.clone(),
                });
                if w == Some("refused") || lines.borrow().is_empty() {
                    return Err("no such column: refused".to_string());
                }
                let lines = lines.borrow();
                let rows = (0..lines.len()).filter(|i| match w {
                    // the conditions the tests send
                    Some("kind = 'lyric'") => kinds[*i] == "lyric",
                    Some(w) => w
                        .strip_prefix("\"id\" IN (")
                        .and_then(|rest| rest.strip_suffix(')'))
                        .is_some_and(|keys| keys.split(", ").any(|key| key == (i + 1).to_string())),
                    None => true,
                });
                Ok(rows
                    .take(k.unwrap_or(usize::MAX))
                    .map(|i| RowSpec {
                        rowid: Some(i as i64 + 1),
                        values: vec![
                            Value::Int(i as i64 + 1),
                            Value::Str(kinds[i].to_string()),
                            Value::Int(lines[i]),
                        ],
                    })
                    .collect())
            },
        ),
        None,
        quarb_relational::quote_double,
    );
    (model, asked)
}

/// A filter set on a model that stands, for one run, as a session
/// sets it for a line (`SQL-OPTIMIZATION.md`, section 7, item 6):
/// the table's listing is read under it in one statement, only its
/// rows are held, and the table is not thereby held whole. Lifted,
/// the listing it read is dropped: the next listing reads the table,
/// and finds the rows it holds again by their keys.
#[test]
fn a_filter_set_on_a_standing_model_lists_for_one_run() {
    let lines = Rc::new(RefCell::new(vec![1, 2, 3, 4, 5, 6]));
    let (model, asked) = standing_model(lines);
    assert!(model.filter_listing("works", "kind = 'lyric'"));
    assert_eq!(model.prefetch("works"), Ok(()));
    assert_eq!(values(&model, "/works/*::id"), vec!["2", "3", "5"]);
    assert_eq!(*asked.borrow(), vec!["works WHERE kind = 'lyric'"]);
    assert_eq!(values(&model, "/works:::n-loaded"), vec!["3"]);
    assert!(!model.holds_whole("works"));
    model.unfilter_listing();
    // the filter is the run's alone: the table's listing reads the
    // table, in the table's order
    assert_eq!(
        values(&model, "/works/*::id"),
        vec!["1", "2", "3", "4", "5", "6"]
    );
    assert_eq!(*asked.borrow(), vec!["works WHERE kind = 'lyric'", "works"]);
    assert!(model.holds_whole("works"));
    // a table held whole takes no filter: its listing is what is
    // held, and no statement is sent for it
    assert!(!model.filter_listing("works", "kind = 'lyric'"));
    assert_eq!(values(&model, "/works/*::id").len(), 6);
    assert_eq!(asked.borrow().len(), 2);
    // a table the model does not list takes none
    assert!(!model.filter_listing("nosuch", "kind = 'lyric'"));
}

/// The rows a session holds stay as they were read (the user's
/// ruling of 2026-12-21 on IM104, "(a)"): a row read by its key and
/// then listed under a filter keeps the values it was read with, and
/// the rows that are new to the model are taken as the database has
/// them now. A model that stands for a session keeps count of the
/// rows that came again with other cells than the ones it holds
/// ("if an inconsistency is detected, a warning should be issued"),
/// the first by its key and its column; a model made for one run is
/// asked none of it.
#[test]
fn a_row_held_stays_as_it_was_read_and_the_difference_is_met() {
    for stands in [true, false] {
        let lines = Rc::new(RefCell::new(vec![1, 2, 3, 4, 5, 6]));
        let (model, asked) = standing_model(lines.clone());
        if stands {
            model.stand();
        }
        assert_eq!(values(&model, "/works/2::lines"), vec!["2"]);
        assert!(model.take_met().rows.is_empty());
        // the database moves: every count is a hundred times what it was
        for n in lines.borrow_mut().iter_mut() {
            *n *= 100;
        }
        assert!(model.filter_listing("works", "kind = 'lyric'"));
        assert_eq!(values(&model, "/works/*::lines"), vec!["2", "300", "500"]);
        model.unfilter_listing();
        assert_eq!(
            *asked.borrow(),
            vec!["works WHERE \"id\" IN (2)", "works WHERE kind = 'lyric'"]
        );
        let met = model.take_met();
        let rows: Vec<String> = met
            .rows
            .iter()
            .map(|m| format!("{} {} {} {}", m.table, m.key, m.column, m.rows))
            .collect();
        match stands {
            true => assert_eq!(rows, vec!["works 2 lines 1"]),
            false => assert!(rows.is_empty(), "{rows:?}"),
        }
        // asked once: nothing is kept after
        assert!(model.take_met().rows.is_empty());
        // and under the whole read that follows the three rows held
        // stay: the one read before the database moved is met again
        // with other cells, the two read after it as they are held
        assert_eq!(
            values(&model, "/works/*::lines"),
            vec!["100", "2", "300", "400", "500", "600"]
        );
        let met = model.take_met();
        assert_eq!(
            met.rows.iter().map(|m| m.rows).sum::<usize>(),
            if stands { 1 } else { 0 }
        );
    }
}

/// A row that comes again as it is held is no difference, whatever
/// its cells hold: a nan is itself.
#[test]
fn a_row_read_again_as_it_is_held_is_met_as_nothing() {
    let model = RelationalModel::lazy_where(
        vec![spec("t", &["id", "f", "s", "n"], Some(0), &[])],
        Rc::new(
            |_: usize, _: &TableSpec, w: Option<&str>, _: Option<usize>| {
                Ok((1..=3)
                    .filter(|i| w.is_none() || *i == 2)
                    .map(|i| RowSpec {
                        rowid: None,
                        values: vec![
                            Value::Int(i),
                            Value::Float(f64::NAN),
                            Value::Str("Iliad".into()),
                            Value::Null,
                        ],
                    })
                    .collect())
            },
        ),
        None,
        quarb_relational::quote_double,
    );
    model.stand();
    assert_eq!(values(&model, "/t/2::s"), vec!["Iliad"]);
    assert_eq!(values(&model, "/t/* @| count"), vec!["3"]);
    assert_eq!(values(&model, "/t:::loaded"), vec!["true"]);
    let met = model.take_met();
    assert!(met.rows.is_empty() && met.refused.is_empty(), "{met:?}");
}

/// A filter the database refuses is told where it is set, by the
/// read that surfaces a fetch's error, and leaves the table unread.
/// A whole read it refuses is kept count of where the model stands
/// for a session, which asks whether its catalog is stale.
#[test]
fn a_refused_read_is_told_and_leaves_the_table_unread() {
    let lines = Rc::new(RefCell::new(vec![1, 2, 3, 4, 5, 6]));
    let (model, asked) = standing_model(lines.clone());
    model.stand();
    assert!(model.filter_listing("works", "refused"));
    assert_eq!(
        model.prefetch("works"),
        Err("no such column: refused".to_string())
    );
    model.unfilter_listing();
    assert_eq!(values(&model, "/works:::n-loaded"), vec!["0"]);
    assert!(model.take_met().refused.is_empty());
    // the database refuses every read from here
    let kept = std::mem::take(&mut *lines.borrow_mut());
    let refused = quarb::run("/works/*::id", &model)
        .expect_err("a refused read")
        .to_string();
    assert!(refused.contains("loading table 'works'"), "{refused}");
    assert_eq!(model.take_met().refused, vec!["works"]);
    assert!(model.take_met().refused.is_empty());
    // and answers again
    *lines.borrow_mut() = kept;
    assert_eq!(values(&model, "/works/*::id").len(), 6);
    assert_eq!(
        *asked.borrow(),
        vec!["works WHERE refused", "works", "works"]
    );
    assert_eq!(model.columns_of("works").map(<[String]>::len), Some(3));
    assert_eq!(model.columns_of("nosuch"), None);
}
