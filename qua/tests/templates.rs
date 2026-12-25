//! Quarq templates over data (design paper: the quasiquote): a
//! data-aware macro filling an expansion from the dataset, and the
//! clock an expansion sees — the run's, `--now` included.

use quarb::Defs;

fn books() -> quarb_json::JsonAdapter {
    quarb_json::JsonAdapter::parse(
        r#"{"row":[
            {"title":"The Iliad","year":-750,"shelf":"A1","genre":"epic"},
            {"title":"Hamlet","year":1603,"shelf":"B2","genre":"tragedy"},
            {"title":"Anna Karenina","year":1877,"shelf":"B2","genre":"novel"},
            {"title":"The Adventures of Tom Sawyer","year":1876,"shelf":"C3","genre":"novel"},
            {"title":"Adventures of Huckleberry Finn","year":1884,"shelf":"C3","genre":"novel"}]}"#,
    )
    .unwrap()
}

fn events() -> quarb_json::JsonAdapter {
    quarb_json::JsonAdapter::parse(
        r#"{"events": [{"what": "deploy", "time": "2026-03-01T09:30"},
            {"what": "alert", "time": "2026-02-28T22:10"},
            {"what": "deploy", "time": "2026-02-27T08:00"},
            {"what": "alert", "time": "2026-03-01T11:45"}]}"#,
    )
    .unwrap()
}

fn values(q: &str, doc: &quarb_json::JsonAdapter, run: &quarb::Run) -> Vec<String> {
    let out = quarb::Query::parse_with(q, &Defs::default(), doc, run)
        .unwrap()
        .run(doc, run)
        .unwrap();
    match out.result {
        quarb::QueryResult::Values(vs) => vs.iter().map(quarb::Value::display_form).collect(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|n| format!("{n:?}")).collect(),
    }
}

#[test]
fn a_data_aware_macro_fills_an_expansion_from_the_data() {
    let doc = books();
    let run = quarb::Run::ambient();
    // (a JSON array's items stand under `/row/*`; the draft's CSV
    // rows are `/row` themselves)
    let q = "macro &later-than-median!($col): q([$col > ${/data/row/* | $col @| median}]); \
             /row/* | &later-than-median!(::year) | ::title";
    assert_eq!(
        quarb::expand_with(q, &Defs::default(), &doc, &run).unwrap(),
        "/row/* @| [::year > 1876] | ::title"
    );
    assert_eq!(
        values(q, &doc, &run),
        ["Anna Karenina", "Adventures of Huckleberry Finn"]
    );
    // the same macro mid-walk refines the step before it
    let q = "macro &later-than-median!($col): q([$col > ${/data/row/* | $col @| median}]); \
             /row/*&later-than-median!(::year)::title";
    assert_eq!(
        quarb::expand_with(q, &Defs::default(), &doc, &run).unwrap(),
        "/row/*[::year > 1876]::title"
    );
    assert_eq!(
        values(q, &doc, &run),
        ["Anna Karenina", "Adventures of Huckleberry Finn"]
    );
}

#[test]
fn an_expansion_freezes_the_clock_a_template_keeps_it_live() {
    let doc = events();
    let mut run = quarb::Run::ambient();
    // 2026-03-01T12:00Z
    run.now = Some((1772366400, 0));
    // the template reads the clock when the query runs
    assert_eq!(
        values(
            "def &last($d): [::time > now() - $d]; /events/*&last(24_h)::what",
            &doc,
            &run
        ),
        ["deploy", "alert", "alert"]
    );
    // the macro writes the instant into the query
    let q = "macro &since($d): q(| [::time > ${now() - $d}]); /events/* | &since(24_h) | ::what";
    assert_eq!(
        quarb::expand_with(q, &Defs::default(), &doc, &run).unwrap(),
        "/events/* @| [::time > 2026-02-28T12:00:00Z] | ::what"
    );
    assert_eq!(values(q, &doc, &run), ["deploy", "alert", "alert"]);
}

#[test]
fn a_fresh_name_hides_from_the_named_view_and_the_positions() {
    let doc = books();
    let run = quarb::Run::ambient();
    let share = "macro &share($col): \
                 q(| .t(^/row/*$col @| sum) | %(::title; share = round($col div $.t; 4)));";
    // the caller's capsa holds no `t`
    assert_eq!(
        values(
            &format!("{share} /row/*[::year > 1800] | .k(1) | &share(::year) | %."),
            &doc,
            &run
        )[0],
        "%(k = 1)"
    );
    // the full view shows it under its fresh spelling
    let full = &values(
        &format!("{share} /row/*[::year > 1800] | .k(1) | &share(::year) | %.*"),
        &doc,
        &run,
    )[0];
    assert!(full.contains("t·1"), "{full}");
    // a positional recall from outside skips it: the caller's own last push
    assert_eq!(
        values(
            &format!("{share} /row/*[::year > 1800] | .k(1) | &share(::year) | $.-1"),
            &doc,
            &run
        )[0],
        "1"
    );
    // and the macro's record reads its own push
    let rows = values(
        &format!("{share} /row/*[::year > 1800] | &share(::year)"),
        &doc,
        &run,
    );
    assert!(
        rows[0].starts_with("%(title = \"Anna Karenina\"; share = 0."),
        "{}",
        rows[0]
    );
}

/// The lines `qua` prints for `query` over `file` in `dir`.
fn qua(dir: &std::path::Path, query: &str, file: &str) -> Vec<String> {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args([query, file])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{query}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect()
}

/// A query in the body of a data-aware macro answers as the same
/// query outside does: the expansion "mounts the queried dataset as
/// the root child `data`, so the body reads the data at expansion
/// time" (spec: Data-aware macros). The adapter the body runs on left
/// forty-two of the trait's methods to their defaults, so a text was
/// not grafted at a step (the count read 0) and a reference was not
/// followed by the node's own property (the read was null); the
/// review of 2026-12-17, graph W1.
#[test]
fn a_macros_body_reads_the_data_as_a_query_outside_does() {
    let dir = std::env::temp_dir().join(format!("quarb-templates-{}-body", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("p.csv"),
        "id,payload\n1,\"{\"\"k\"\": 1}\"\n2,\"{\"\"k\"\": 2}\"\n3,plain\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("ref.json"),
        r##"{"defs": {"a": {"v": 7}}, "use": {"$ref": "#/defs/a"}}"##,
    )
    .unwrap();

    // a cell of a row, named by its column under a notation
    assert_eq!(
        qua(&dir, "/row/payload<json>/k | 1 @| count", "p.csv"),
        ["2"]
    );
    assert_eq!(
        qua(
            &dir,
            "macro &m!: q(@(${/data/row/payload<json>/k | 1 @| count})); ^ | &m!",
            "p.csv"
        ),
        ["@(2)"]
    );
    // a reference followed by the node's own property
    assert_eq!(qua(&dir, "/use-->::v", "ref.json"), ["7"]);
    assert_eq!(
        qua(
            &dir,
            "macro &m!: q(@(${/data/use-->::v})); ^ | &m!",
            "ref.json"
        ),
        ["@(7)"]
    );
    // a text grafted on demand: the composing layer stands behind
    // the data (the body was refused, "this host has none")
    assert_eq!(
        qua(
            &dir,
            "macro &m!: q(@(${/data/row | ::payload | graft(json) | ::k @| sum})); ^ | &m!",
            "p.csv"
        ),
        ["@(3)"]
    );
    // what a node records of itself: its path under its mount (it
    // read "/data/use", the path from the expansion's root) and the
    // keys it answers (none were listed)
    assert_eq!(
        qua(&dir, "/use | @(:path; :meta)", "ref.json"),
        [r#"@("/use"; @(:::type; :::length))"#]
    );
    assert_eq!(
        qua(
            &dir,
            "macro &m!: q(@(${/data/use | @(:path; :meta)})); ^ | &m!",
            "ref.json"
        ),
        [r#"@(@("/use"; @(:::type; :::length)))"#]
    );
    let _ = std::fs::remove_dir_all(&dir);
}
