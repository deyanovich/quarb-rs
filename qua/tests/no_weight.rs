//! A budget no edge can pay is told (spec: the budget quantifier;
//! the user's ruling of 2026-11-28, relayed by lang, of the sixth
//! silent answer of his sitting: "Agreed, warning, NO_WEIGHT"). A
//! budget sums the weights of its dimension; an edge that carries
//! none of it is not crossed. Where none of the edges a budget's
//! walks tried carries the dimension, the walk goes nowhere and
//! answered its start alone, exit 0: a slip of a letter, `kg` for
//! `km`, or a model whose `weights(...)` lacks it. The answer stays
//! what it was, and the budget is told once, with its unit and the
//! units of the weights those edges do carry.

use std::path::PathBuf;

/// Four towns on a road, A to B to C to D; every leg carries its
/// kilometres, the last one no hours.
fn roads(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-no-weight-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("nodes.csv"), "id\nA\nB\nC\nD\n").unwrap();
    std::fs::write(
        dir.join("edges.csv"),
        "a,b,km,h\nA,B,3,1\nB,C,5,2\nC,D,4,\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("r.model"),
        "mount nodes: nodes.csv;\nmount edges: edges.csv;\n\
         ref /edges/row::a --> /nodes/row[::id = $];\n\
         ref /edges/row::b --> /nodes/row[::id = $];\n\
         edge /edges/row: ::a -- ::b as e weights(::km<_km>; ::h<_h>);\n",
    )
    .unwrap();
    dir
}

fn run(dir: &std::path::Path, query: &str, flags: &[&str]) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(["--model", "r.model"])
        .args(flags)
        .arg(query)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap()
}

/// The answer's lines and what was told beside it.
fn told(dir: &std::path::Path, query: &str) -> (Vec<String>, Vec<String>) {
    let out = run(dir, query, &[]);
    assert!(
        out.status.success(),
        "{query}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let lines = |bytes: &[u8]| -> Vec<String> {
        String::from_utf8_lossy(bytes)
            .lines()
            .map(str::to_string)
            .collect()
    };
    (lines(&out.stdout), lines(&out.stderr))
}

/// A line: the budget as written its site, what its edges showed,
/// and the door.
fn line(brace: &str, met: &str) -> String {
    format!(
        "warning NO_WEIGHT ({brace}): the budget is in kg, and {met}. Spell it another way: \
         qua man NO_WEIGHT"
    )
}

const FROM_A: &str = "/nodes/row[::id = \"A\"]";

#[test]
fn a_budget_in_a_dimension_no_edge_carries_is_told() {
    let dir = roads("told");
    // within ten kilometres of A: A, B at 3, C at 8
    let (rows, lines) = told(
        &dir,
        &format!("{FROM_A}(->*){{;10_km}} @| collapse @| count"),
    );
    assert_eq!(rows, ["3"]);
    assert_eq!(lines, [""; 0]);
    // a slip of one letter: the start alone, and it is said
    let (rows, lines) = told(
        &dir,
        &format!("{FROM_A}(->*){{;10_kg}} @| collapse @| count"),
    );
    assert_eq!(rows, ["1"]);
    assert_eq!(
        lines,
        [line(
            "{;10_kg}",
            "the 1 edge it tried carries no weight of that dimension, so the walk crossed none; \
             it carries weights in km and h"
        )]
    );
    // from every town: one line for the budget as written, over all
    // its walks, the three legs of the road
    let (rows, lines) = told(&dir, "/nodes/row(->*){;10_kg} @| collapse @| count");
    assert_eq!(rows, ["4"]);
    assert_eq!(
        lines,
        [line(
            "{;10_kg}",
            "none of the 3 edges it tried carries a weight of that dimension, so the walk \
             crossed none; they carry weights in km and h"
        )]
    );
    // the star unit, which bounds nothing, asks the same of the edges
    let (rows, lines) = told(&dir, &format!("{FROM_A}(->*){{*_kg}} @| collapse @| count"));
    assert_eq!(rows, ["1"]);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with("warning NO_WEIGHT ({*_kg}): the budget is in kg"),
        "{lines:?}"
    );
}

#[test]
fn an_edge_that_lacks_the_weight_among_edges_that_carry_it_is_data() {
    let dir = roads("data");
    // within ten hours of A: the last leg carries no hours and is
    // not crossed, the others are. Nothing to tell.
    let (rows, lines) = told(
        &dir,
        &format!("{FROM_A}(->*){{;10_h}} @| collapse @| count"),
    );
    assert_eq!(rows, ["3"]);
    assert_eq!(lines, [""; 0]);
    // a start that has no edge to try: nothing to tell either
    let (rows, lines) = told(
        &dir,
        "/nodes/row[::id = \"D\"](->*){;10_kg} @| collapse @| count",
    );
    assert_eq!(rows, ["1"]);
    assert_eq!(lines, [""; 0]);
    // where the one leg a run tries lacks it, that run is told: the
    // verdict is of the edges the budget's walks tried
    let (rows, lines) = told(&dir, "/nodes/row[::id = \"C\"](->*){;10_h} | ::id");
    assert_eq!(rows, ["C"]);
    assert_eq!(
        lines,
        [
            "warning NO_WEIGHT ({;10_h}): the budget is in h, and the 1 edge it tried carries no \
          weight of that dimension, so the walk crossed none; it carries a weight in km. Spell \
          it another way: qua man NO_WEIGHT"
        ]
    );
}

#[test]
fn a_stacked_and_a_nested_budget_are_each_told_of_their_own_legs() {
    let dir = roads("nested");
    // two braces on one group: the first is paid, the second never
    let (rows, lines) = told(
        &dir,
        &format!("{FROM_A}(->*){{;10_km}}{{;1_kg}} @| collapse @| count"),
    );
    assert_eq!(rows, ["1"]);
    let second = line(
        "{;1_kg}",
        "the 1 edge it tried carries no weight of that dimension, so the walk crossed none; it \
         carries weights in km and h",
    );
    assert_eq!(lines, [second.clone()]);
    // a group inside a budgeted group is walked under the outer
    // budget too: the outer one is told
    let (rows, lines) = told(
        &dir,
        &format!("{FROM_A}((->*){{;10_km}}){{;1_kg}} @| collapse @| count"),
    );
    assert_eq!(rows, ["1"]);
    assert_eq!(lines, [second]);
}

#[test]
fn the_warning_fails_a_run_that_asks_for_that_and_has_its_page() {
    let dir = roads("exit");
    let out = run(
        &dir,
        &format!("{FROM_A}(->*){{;10_kg}} @| collapse @| count"),
        &["--fail-on-warning"],
    );
    assert_eq!(out.status.code(), Some(3));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "1");
    let page = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(["man", "NO_WEIGHT"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(page.status.success());
    let page = String::from_utf8_lossy(&page.stdout).to_string();
    assert!(page.starts_with("NO_WEIGHT — warning, spec"), "{page}");
    assert!(page.contains("`weights(...)`"), "{page}");
}
