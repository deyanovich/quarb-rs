//! What a value keeps of its origins comes in three layers (spec:
//! Provenance of a Value; the user's rulings of 2026-12-05, D1, D9,
//! D2, AS108, AS109): a count of its data points for each source,
//! always; the origins themselves while they are few, the first
//! eight distinct coordinates; and every origin for the run that
//! asks (`--origins`).
//!
//! A value with more origins than it keeps has one entry for each
//! source INSTEAD, the entry that stands for many: the node above
//! its data points there, their count, whether the count is an upper
//! bound, and for an aggregate at the top level the text of the
//! query before it. The line writes it `LOCATOR×COUNT`, with `≤`
//! before an upper bound. Until 0.78 such a value listed its first
//! eight origins and ended in `;+N`.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-many-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut big = String::from("n,g\n");
    for i in 1..=2000 {
        big.push_str(&format!("{i},{}\n", if i % 2 == 1 { "a" } else { "b" }));
    }
    std::fs::write(dir.join("big.csv"), big).unwrap();
    let mut small = String::from("n\n");
    for i in 1..=30 {
        small.push_str(&format!("{i}\n"));
    }
    std::fs::write(dir.join("small.csv"), small).unwrap();
    dir
}

/// Standard output trimmed, with nothing on standard error.
fn qua(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .arg("--reproducible")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{args:?}: {err}");
    assert_eq!(err, "", "{args:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn past_the_bound_a_value_has_one_entry_for_each_source() {
    let d = fixture("entry");
    let named = ["big=big.csv", "small=small.csv"];
    let one = |q: &str| qua(&d, &[q, named[0], named[1]]);
    // every origin kept: an entry for each datum
    assert_eq!(
        one("/big/row[..3]::n @| sum | :%provenance:text"),
        "?big:/row[1]::n;\
         big:/row[2]::n;\
         big:/row[3]::n"
    );
    assert_eq!(one("/big/row[..8]::n @| sum | :@provenance | count"), "8");
    // one more than is kept: the entry that stands for many, alone
    assert_eq!(
        one("/big/row[..9]::n @| sum | :%provenance:text"),
        "?big:/row×9"
    );
    assert_eq!(
        one("/big/row::n @| sum | :%provenance:text"),
        "?big:/row×2000"
    );
    assert_eq!(
        one("/big/row::n @| sum | :%provenance"),
        r#"%(source = "big"; path = "/row"; field = null; instant = null; instant-from = null; dpid = null; node-digest = null; ancestry-digest = null; subtree-digest = null; claim = null; count = 2000; at-most = false; query = "/big/row::n"; elided = 0; text = "?big:/row×2000")"#
    );
    // every source stands in the line
    assert_eq!(
        one("/*/row::n @| sum | :%provenance:text"),
        "?big:/row×2000;small:/row×30"
    );
    assert_eq!(one("/*/row::n @| sum | :@provenance | count"), "2");
    assert_eq!(
        one("/*/row::n @| sum | :@provenance | $_[2] | :count"),
        "30"
    );
    // the origins kept by name are the first eight coordinates
    assert_eq!(one("/big/row::n @| sum | :@origin | count"), "8");
    // a source mounted alone is named as it would be beside others,
    // and the root is the node above the rows
    assert_eq!(
        qua(&d, &["/row::n @| sum | :%provenance:text", "big.csv"]),
        "?big:/row×2000"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A data point is a node, counted once however many commands or
/// properties were read at it, and the count is exact while the
/// value's data points are told apart: a few runs of evenly spaced
/// nodes, as the rows of a file in their order are.
#[test]
fn the_count_is_of_nodes_and_exact_while_they_are_told_apart() {
    let d = fixture("count");
    let one = |q: &str| qua(&d, &[q, "big=big.csv"]);
    for (query, answer) in [
        // two properties of each row: the rows are counted
        (
            r#"/big/row | ::n ++ ::g @| @ | :%provenance:text"#,
            "?big:/row×2000",
        ),
        // a fold inside a record, beside a count of the same rows
        (
            "/big/row @| %(s = (::n | sum); c = count) | :s:%provenance:text",
            "?big:/row×2000",
        ),
        // the same rows folded twice and combined
        (
            "/big/row::n @| sum | .a | (/big/row::n @| count) | $.a + $_ | :%provenance:text",
            "?big:/row×2000",
        ),
        // every other row, and the two halves combined
        (
            r#"/big/row[::g = "a"]::n @| sum | :%provenance:text"#,
            "?big:/row×1000",
        ),
        (
            r#"/big/row[::g = "a"]::n @| sum | .a | (/big/row[::g = "b"]::n @| sum) | $.a + $_ | :%provenance:text"#,
            "?big:/row×2000",
        ),
        // two folds that share rows 1001 to 1200
        (
            "/big/row[..1200]::n @| sum | .a | (/big/row[1001..]::n @| sum) | $.a + $_ | :%provenance:text",
            "?big:/row×2000",
        ),
        // each group its own rows
        (
            "/big/row @|{.::g} %($.g; c = count) | :c:%provenance:text",
            "?big:/row×1000\n?big:/row×1000",
        ),
    ] {
        assert_eq!(one(query), answer, "{query}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// The path of an entry that stands for many is what the paths of its
/// data points share, in every case (the user's rulings of 2026-12-23
/// on L126, "agreed, (a)", and L127, "agreed, (b)"): the rows that a
/// condition keeps, which are no few runs of evenly spaced rows, the
/// lines of the speeches of one speaker in a play, a step with its
/// ordinal where the points agree in that too, and the keyed rows of
/// a table, which share the table. Until 0.80 the path was that of
/// the nearest node above the points, `/` for the rows of a file.
#[test]
fn a_selection_keeps_the_path_its_points_share() {
    let d = fixture("shared");
    // rows that a condition keeps: more runs than the entry tells
    // apart, the count still exact
    let kept = "/row[::n<int> mod 7 = 3 || ::n<int> mod 11 = 5]::n<int> @| sum";
    assert_eq!(
        qua(&d, &[&format!("{kept} | :%provenance:text"), "big.csv"]),
        "?big:/row×442"
    );
    assert_eq!(
        qua(&d, &[&format!("{kept} | :%provenance:path"), "big.csv"]),
        "/row"
    );
    assert_eq!(
        qua(&d, &["--prov", kept, "big.csv"]),
        "442221\n    big:/row×442"
    );
    // a play: the lines of one speaker, under several scenes of
    // several acts
    let mut play = String::from("<play>");
    for act in 1..=3 {
        play.push_str("<act>");
        for scene in 1..=4 {
            play.push_str("<scene>");
            for sp in 1..=6 {
                let who = if (act + scene + sp) % 3 == 0 {
                    "HAMLET"
                } else {
                    "HORATIO"
                };
                play.push_str(&format!(
                    "<sp who=\"{who}\"><line>{act}</line><line>{scene}</line></sp>"
                ));
            }
            play.push_str("</scene>");
        }
        play.push_str("</act>");
    }
    play.push_str("</play>");
    std::fs::write(d.join("play.xml"), play).unwrap();
    let of = |q: &str| {
        qua(
            &d,
            &[
                "--origins",
                "2",
                &format!("{q} @| count | :%provenance:text"),
                "play.xml",
            ],
        )
    };
    assert_eq!(
        of("//sp[::who = \"HAMLET\"]/line"),
        "?play:/play/act/scene/sp/line×48"
    );
    // a step keeps its ordinal where the points agree in it: the
    // lines of one scene, and those of every act's second scene
    assert_eq!(
        of("/play/act[2]/scene[3]/sp/line"),
        "?play:/play/act[2]/scene[3]/sp/line×12"
    );
    assert_eq!(
        of("/play/act/scene[2]/sp[::who = \"HAMLET\"]/line"),
        "?play:/play/act/scene[2]/sp/line×12"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Where the data points are no longer told apart the count is an
/// upper bound, and the entry says so: `≤` in the line, `at-most` in
/// the record. It is never under the true number. The path is still
/// what the points' paths share, kept as they came in.
#[test]
fn a_count_that_may_hold_a_data_point_twice_is_an_upper_bound() {
    let d = fixture("bound");
    let one = |q: &str| qua(&d, &["--seed", "7", q, "big=big.csv"]);
    assert_eq!(
        one("/big/row::n @| shuffle @| sum | :%provenance:text"),
        "?big:/row×≤2000"
    );
    assert_eq!(
        one("/big/row::n @| shuffle @| sum | :%provenance:at-most"),
        "true"
    );
    assert_eq!(one("/big/row::n @| sum | :%provenance:at-most"), "false");
    let _ = std::fs::remove_dir_all(&d);
}

/// For an aggregate at the top level the entry holds the text of the
/// query before it, which returns the data points when it is run.
#[test]
fn the_entry_of_a_top_level_aggregate_holds_the_query_before_it() {
    let d = fixture("query");
    let one = |q: &str| qua(&d, &[q, "big=big.csv"]);
    assert_eq!(
        one("/big/row::n @| sum | :%provenance:query"),
        "/big/row::n"
    );
    assert_eq!(
        one("/big/row::n @| count | :%provenance:query"),
        "/big/row::n"
    );
    let before = r#"/big/row[::g = "a"]::n | * 2"#;
    assert_eq!(
        one(&format!("{before} @| sum | :%provenance:query")),
        before
    );
    // run again, it returns as many values as the entry counts
    assert_eq!(one(&format!("{before} @| count")), "1000");
    assert_eq!(
        one(&format!("{before} @| sum | :%provenance:count")),
        "1000"
    );
    // an entry of one datum has none, and two folds of two queries
    // combined have none
    assert_eq!(one("/big/row[..2]::n @| sum | :%provenance:query"), "null");
    assert_eq!(
        one("/big/row::n @| sum | .a | (/big/row::g @| count) | $.a + $_ | :%provenance:query"),
        "null"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `--origins` takes the bound, a number or `all`, and eight where
/// it is not given.
#[test]
fn the_switch_sets_the_bound() {
    let d = fixture("switch");
    let run = |args: &[&str]| qua(&d, args);
    let q = "/big/row[..5]::n @| sum | :%provenance:text";
    assert_eq!(
        run(&[q, "big=big.csv"]),
        "?big:/row[1]::n;\
         big:/row[2]::n;\
         big:/row[3]::n;\
         big:/row[4]::n;\
         big:/row[5]::n"
    );
    assert_eq!(run(&["--origins", "3", q, "big=big.csv"]), "?big:/row×5");
    assert_eq!(
        run(&[
            "--origins",
            "all",
            "/big/row::n @| sum | :@provenance | count",
            "big=big.csv"
        ]),
        "2000"
    );
    assert_eq!(
        run(&[
            "--origins",
            "all",
            "/big/row::n @| sum | :@origin | count",
            "big=big.csv"
        ]),
        "2000"
    );
    // no bound of none, and no word but `all`
    for bad in ["0", "some", "-1"] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
            .current_dir(&d)
            .args(["--origins", bad, "/row", "big.csv"])
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert!(!out.status.success(), "--origins {bad}");
    }
    let _ = std::fs::remove_dir_all(&d);
}
