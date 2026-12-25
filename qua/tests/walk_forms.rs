//! The walk's shorter forms change no answer (the review of
//! 2026-11-23). A quantified group is walked exactly, one walk per
//! history, or in a form that has fewer walks in flight: the set walk
//! (one arrival per node), the merge under an acyclic promise, the
//! search by total under a cost budget. Each asks what the group
//! reads before it runs, and a read that tells two walks to one node
//! apart takes the exact walk: the same question written with a
//! count, which is always exact, must answer the same.
//!
//! Beside them: two walks of two totals are two walks under a budget,
//! a budget weighs the legs of a group nested inside it, each level
//! keeping its own total, a tie cut at the quantifier bound is said,
//! and `edges` refuses what is written on a group and not read.

use std::path::{Path, PathBuf};

const REFS: &str = "ref /links/*::from --> /nodes/*[::name = $];\n\
                    ref /links/*::to --> /nodes/*[::name = $];\n";

/// A graph by its edges, each `(from, to, fare)`; the nodes are the
/// names in order of first mention.
fn graph(edges: &[(&str, &str, u32)]) -> String {
    let mut names: Vec<&str> = Vec::new();
    for (a, b, _) in edges {
        for n in [a, b] {
            if !names.contains(n) {
                names.push(n);
            }
        }
    }
    let nodes: Vec<String> = names
        .iter()
        .map(|n| format!(r#"{{"name": "{n}"}}"#))
        .collect();
    let links: Vec<String> = edges
        .iter()
        .map(|(a, b, f)| format!(r#"{{"from": "{a}", "to": "{b}", "kind": "x", "fare": {f}}}"#))
        .collect();
    format!(
        r#"{{"nodes": [{}], "links": [{}]}}"#,
        nodes.join(", "),
        links.join(", ")
    )
}

fn fixture(tag: &str, edges: &[(&str, &str, u32)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-walkforms-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("g.json"), graph(edges)).unwrap();
    let edge = "edge /links/*: ::from -- ::to as ::kind weights(::fare<_EUR>)";
    std::fs::write(dir.join("plain.model"), format!("{REFS}{edge};\n")).unwrap();
    std::fs::write(
        dir.join("acyclic.model"),
        format!("{REFS}{edge} acyclic;\n"),
    )
    .unwrap();
    dir
}

fn run(dir: &Path, pre: &[&str], model: &str, query: &str) -> Result<Vec<String>, String> {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(pre)
        .args(["--model", model, query, "g.json"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    match out.status.success() {
        true => Ok(String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect()),
        false => Err(String::from_utf8_lossy(&out.stderr).to_string()),
    }
}

fn lines(dir: &Path, model: &str, query: &str) -> Vec<String> {
    run(dir, &[], model, query).unwrap_or_else(|e| panic!("{query}: {e}"))
}

fn refused(dir: &Path, pre: &[&str], model: &str, query: &str) -> String {
    match run(dir, pre, model, query) {
        Ok(out) => panic!("{query}: expected a refusal, got {out:?}"),
        Err(e) => e,
    }
}

const FROM_A: &str = r#"/nodes/*[::name = "A"]"#;

/// X is one step from A and two through B; Y is one step past X.
const TWO_WAYS: &[(&str, &str, u32)] =
    &[("A", "X", 5), ("A", "B", 1), ("B", "X", 1), ("X", "Y", 1)];

/// A step's condition that reads the repetition tells the two
/// arrivals at X apart: the second repetition admits X alone, so Y is
/// reached only through the arrival of the second repetition. The
/// set walk kept the first arrival and lost Y.
#[test]
fn a_steps_condition_on_the_repetition_takes_the_exact_walk() {
    let d = fixture("iter", TWO_WAYS);
    let body = r#"->*[$iter != 2 || ::name = "X"]"#;
    let counted = lines(
        &d,
        "plain.model",
        &format!("{FROM_A}({body}){{1;5}} @| collapse | ::name"),
    );
    assert_eq!(counted, ["X", "B", "Y"]);
    assert_eq!(
        lines(
            &d,
            "plain.model",
            &format!("{FROM_A}({body})+ @| collapse | ::name")
        ),
        counted
    );
    assert_eq!(
        lines(
            &d,
            "plain.model",
            &format!(r#"{FROM_A}({body})+[::name = "Y"]?::name"#)
        ),
        ["Y"]
    );
    // and under a budget the search by total is not taken: the
    // lightest walk to Y within two repetitions goes by X at 5
    for fact in ["$iter", "$steps"] {
        assert_eq!(
            lines(
                &d,
                "plain.model",
                &format!(r#"{FROM_A}(->*[{fact} <= 2]){{;300_EUR}}[::name = "Y"]? | $total"#)
            ),
            ["6_EUR"],
            "{fact}"
        );
    }
}

/// The search by total settles a node at its least total whatever
/// the walk recorded. A guard that reads the record is asked of the
/// dearer walk too: the walk whose first node is X costs 6, and the
/// lightest walk to Y, 3, goes by B.
#[test]
fn a_guard_on_what_the_walk_recorded_takes_the_exact_walk() {
    let d = fixture("capsa", TWO_WAYS);
    for braces in ["{1;5}{;300_EUR}", "{;300_EUR}"] {
        assert_eq!(
            lines(
                &d,
                "plain.model",
                &format!(r#"{FROM_A}(->* .(::name)){braces}[::name = "Y" && $.1 = "X"]? | $total"#)
            ),
            ["6_EUR"],
            "{braces}"
        );
    }
    // a guard on the node alone is still searched, and answers the
    // lightest
    assert_eq!(
        lines(
            &d,
            "plain.model",
            &format!(r#"{FROM_A}(->* .(::name)){{;300_EUR}}[::name = "Y"]? | $total"#)
        ),
        ["3_EUR"]
    );
}

/// An acyclic promise changes no answer: two histories of two and
/// three steps reach Y by one edge in one outer repetition, and a
/// guard on the count of steps tells them apart. The promise's merge
/// folded them and the guard was asked of one.
#[test]
fn a_guard_on_the_step_count_is_not_merged_under_the_promise() {
    let d = fixture("promise", TWO_WAYS);
    for q in [
        format!("{FROM_A}((->x){{1;2}}){{2}}[$steps = 3]?::name"),
        format!("{FROM_A}((->x){{1;2}}){{2}}[$steps = 3] @| collapse | ::name"),
    ] {
        let plain = lines(&d, "plain.model", &q);
        assert_eq!(plain, ["Y"], "{q}");
        assert_eq!(lines(&d, "acyclic.model", &q), plain, "{q}");
    }
}

/// Two walks cross A, B, C, D to E by the edge from D: one costs 4,
/// one 12. They are two walks under a budget, whose totals differ;
/// folded, a higher ceiling lost the cheaper one.
#[test]
fn two_walks_of_two_totals_are_two_under_a_budget() {
    let d = fixture(
        "totals",
        &[
            ("A", "C", 5),
            ("A", "B", 1),
            ("B", "C", 1),
            ("C", "B", 1),
            ("C", "D", 1),
            ("B", "D", 5),
            ("D", "E", 1),
        ],
    );
    let mut totals = lines(
        &d,
        "plain.model",
        &format!(r#"{FROM_A}(->*){{;300_EUR}}[::name = "E"] | $total"#),
    );
    totals.sort();
    assert_eq!(totals, ["12_EUR", "4_EUR", "7_EUR", "7_EUR"]);
    // the lightest is 4 in every form
    for braces in ["{;300_EUR}", "{1;9}{;300_EUR}", "{4}{;300_EUR}"] {
        assert_eq!(
            lines(
                &d,
                "plain.model",
                &format!(r#"{FROM_A}(->*){braces}[::name = "E"]? | $total"#)
            ),
            ["4_EUR"],
            "{braces}"
        );
    }
    // and a ceiling of 11 or of 12 keeps it
    for ceiling in [11, 12] {
        let found = lines(
            &d,
            "plain.model",
            &format!(r#"{FROM_A}(->*){{;{ceiling}_EUR}}[::name = "E"] | $total"#),
        );
        assert!(found.contains(&"4_EUR".to_string()), "{ceiling}: {found:?}");
    }
}

/// A budget weighs every leg walked under it, those of a group nested
/// inside among them (the user, 2026-11-23, of the refusal 0.74 gave
/// such a form: "OK, make impl enqueue it for 0.75"). The nested walk
/// begins costs of its own and the walk around it keeps its own
/// beside: `$total` reads the nearest group's, `$total2` the group's
/// around it. Until 0.74 the outer budget bounded nothing and
/// `$total` read the first leg.
#[test]
fn a_budget_weighs_the_legs_of_a_group_nested_inside() {
    let d = fixture(
        "nested",
        &[
            ("A", "B", 10),
            ("B", "C", 10),
            ("C", "D", 10),
            ("D", "E", 10),
            ("E", "F", 10),
        ],
    );
    let run = |q: &str| lines(&d, "plain.model", &format!("{FROM_A}{q}"));
    // each nested form answers as the same walk written in one group
    for (nested, flat) in [
        ("((->x){1}){;15_EUR}::name", "(->x){;15_EUR}::name"),
        ("((->x){1}){;25_EUR} | $total", "(->x){;25_EUR} | $total"),
        (
            "((->x){1}){20_EUR;35_EUR} | %(n = ::name; t = $total)",
            "(->x){20_EUR;35_EUR} | %(n = ::name; t = $total)",
        ),
        (
            "(->x (->x){1}){;45_EUR} | $total",
            "(->x ->x){;45_EUR} | $total",
        ),
    ] {
        let answer = run(flat);
        assert!(!answer.is_empty(), "{flat}");
        assert_eq!(run(nested), answer, "{nested}");
    }
    assert_eq!(run("((->x){1}){;15_EUR}::name"), ["A", "B"]);
    // the inner group takes one step or two, and the outer ceiling
    // ends the walk that would take the third leg
    assert_eq!(
        run("(->x (->x){1;2}){;35_EUR} | %(n = ::name; t = $total)"),
        [
            r#"%(n = "A"; t = 0_EUR)"#,
            r#"%(n = "C"; t = 20_EUR)"#,
            r#"%(n = "D"; t = 30_EUR)"#,
        ]
    );
    // A budget at each level: the inner walk begins anew in every
    // repetition of the outer one, which sums them all. C is two
    // repetitions of one leg, 10_EUR under the inner brace and
    // 20_EUR under the outer.
    assert_eq!(
        run(
            "((->x .p(%(i = $total; o = $total2))){1;}{;15_EUR}){;25_EUR} \
             | %(n = ::name; p = $.p ?? null)"
        ),
        [
            r#"%(n = "A"; p = null)"#,
            r#"%(n = "B"; p = %(i = 10_EUR; o = 10_EUR))"#,
            r#"%(n = "C"; p = %(i = 10_EUR; o = 20_EUR))"#,
        ]
    );
    // the outer total in the inner group's guard, and the outer
    // braces' costs as a list: a count brace's steps, a budget's cost
    assert_eq!(
        run("((->x){1;2}[$total2 >= 20_EUR]){;45_EUR} | %(n = ::name; t = $total)"),
        [
            r#"%(n = "A"; t = 0_EUR)"#,
            r#"%(n = "C"; t = 20_EUR)"#,
            r#"%(n = "D"; t = 30_EUR)"#,
            r#"%(n = "E"; t = 40_EUR)"#,
        ]
    );
    assert_eq!(
        run("((->x .o(@total2)){1;2}){1}{;35_EUR} | %(n = ::name; o = $.o)"),
        [
            r#"%(n = "B"; o = @(1; 10_EUR))"#,
            r#"%(n = "C"; o = @(2; 20_EUR))"#,
        ]
    );
    // a budget on the inner group alone weighs its own, as before
    assert_eq!(run("((->x){;15_EUR}){1}::name"), ["A", "B"]);
}

/// A repetition of a group in which no step is walked adds no walk,
/// and the walk does not go on from it (the user, 2026-11-25: "yes,
/// first reading"). A group nested inside may admit a walk of no
/// steps: a quantifier around it repeated the standing path to the
/// quantifier bound and was refused there. The empty repetition
/// fills the quantifier's floor all the same, the pattern read as a
/// regular expression over the edges, each sequence of edges one
/// walk; it is never counted, so `$iter` is the repetitions that
/// walked a step, zero at the start.
#[test]
fn a_repetition_that_walks_no_step_adds_no_walk() {
    let d = fixture("nostep", &[("A", "B", 10), ("B", "C", 10), ("C", "D", 10)]);
    let run = |q: &str| lines(&d, "plain.model", &format!("{FROM_A}{q}"));
    let all = ["A", "B", "C", "D"];
    // as before the rule
    assert_eq!(run("(->x)*::name"), all);
    assert_eq!(run("((->x)+)+::name"), ["B", "C", "D"]);
    assert_eq!(run("((->x){1;})*::name"), all);
    assert_eq!(run("((->x)*){1;3}::name"), all);
    assert_eq!(run("((->x)*){2}::name"), all);
    // refused at the quantifier bound until the rule
    assert_eq!(run("((->x)*)+::name"), all);
    assert_eq!(run("((->x)*)*::name"), all);
    assert_eq!(run("((->x){;2})+::name"), all);
    // The counters: the division with the fewest repetitions, the
    // empty ones not counted. (`{2}` read 2 at every node, the start
    // among them, two empty repetitions.)
    assert_eq!(
        run("((->x)*){2} | %(n = ::name; i = $iter; s = $steps)"),
        [
            r#"%(n = "A"; i = 0; s = 0)"#,
            r#"%(n = "B"; i = 1; s = 1)"#,
            r#"%(n = "C"; i = 1; s = 2)"#,
            r#"%(n = "D"; i = 1; s = 3)"#,
        ]
    );
    // What an empty repetition pushed goes with it: the start
    // carries no push, and B is reached by one repetition alone.
    // (The start answered twice, with 1 and with 2.)
    assert_eq!(
        run("((->x)* .p($iter)){1;2} | %(n = ::name; p = $.p ?? null)"),
        [
            r#"%(n = "A"; p = null)"#,
            r#"%(n = "B"; p = 1)"#,
            r#"%(n = "C"; p = 1)"#,
            r#"%(n = "D"; p = 1)"#,
            r#"%(n = "C"; p = 2)"#,
            r#"%(n = "D"; p = 2)"#,
        ]
    );
    // a budget at each level with no floor inside answers as its
    // floored form does
    assert_eq!(
        run("((->x){;15_EUR}){;25_EUR}::name"),
        run("((->x){1;}{;15_EUR}){;25_EUR}::name")
    );
    assert_eq!(run("((->x){;15_EUR}){;25_EUR}::name"), ["A", "B", "C"]);
    // the nearest and the farthest
    assert_eq!(run("((->x)*)+?::name"), ["A"]);
    assert_eq!(run("((->x)*)+!::name"), ["D"]);

    // The quantifier bound is for a walk that really grows past it:
    // a chain of forty links under an exact walk is refused as ever.
    let names: Vec<String> = (0..=40).map(|i| format!("N{i}")).collect();
    let chain: Vec<(&str, &str, u32)> = names
        .windows(2)
        .map(|w| (w[0].as_str(), w[1].as_str(), 1))
        .collect();
    let long = fixture("nostep-long", &chain);
    let e = refused(
        &long,
        &[],
        "plain.model",
        r#"/nodes/*[::name = "N0"]((->x)*)+ @| count"#,
    );
    assert!(e.contains("QUANTIFIER_BOUND"), "{e}");
}

/// A walk that ties with the answer and is cut at the quantifier
/// bound leaves the tie unsaid: the search by total refused only a
/// cut below the answer's total. B is 10 from A; D is 10 too, two
/// legs of no weight further.
#[test]
fn a_tie_cut_at_the_quantifier_bound_is_refused() {
    let d = fixture("tie", &[("A", "B", 10), ("B", "C", 0), ("C", "D", 0)]);
    let q = format!(r#"{FROM_A}(->*){{;300_EUR}}[::name = "B" || ::name = "D"]? | ::name"#);
    assert_eq!(lines(&d, "plain.model", &q), ["B", "D"]);
    let e = refused(&d, &["--quantifier-bound", "2"], "plain.model", &q);
    assert!(e.contains("QUANTIFIER_BOUND"), "{e}");
}

/// The cycle refusal names the node the walk began at. The ground is
/// kept sorted, and its first node was printed: a walk from the
/// third node was said to begin at the first.
#[test]
fn the_cycle_refusal_names_the_walks_start() {
    let d = fixture("cycle", &[("C", "A", 1), ("A", "B", 1), ("B", "C", 1)]);
    // the nodes in order of first mention: C, A, B
    let e = refused(
        &d,
        &[],
        "acyclic.model",
        r#"/nodes/*[::name = "B"](->x){1;5}::name"#,
    );
    assert!(
        e.contains("the walk from /nodes/3 returns to /nodes/3 after 3 steps"),
        "{e}"
    );
}

/// `edges` reads the alternatives of a group and nothing written on
/// the group: a guard there was dropped in silence, and every edge
/// answered.
#[test]
fn edges_refuses_what_is_written_on_a_group() {
    let d = fixture("edges", TWO_WAYS);
    assert_eq!(
        lines(&d, "plain.model", "/nodes/* @| edges((->x|<-x)) | count"),
        lines(&d, "plain.model", "/nodes/* @| edges(--x) | count")
    );
    for group in [
        r#"(->x|<-x)[::name = "B"]"#,
        "(->x|<-x){1}{;5_EUR}",
        "(->x|<-x)?",
    ] {
        let e = refused(
            &d,
            &[],
            "plain.model",
            &format!("/nodes/* @| edges({group}) | count"),
        );
        assert!(e.contains("nothing written on the group"), "{group}: {e}");
    }
    // a condition on the step is read
    assert_eq!(
        lines(
            &d,
            "plain.model",
            r#"/nodes/* @| edges(->x[::name = "B"]) | count"#
        ),
        ["1"]
    );
}

/// A history mounted by name keeps the promise it carries when it is
/// mounted alone (spec: Model Files, Acyclic links: "a history
/// mounted from a repository, carries the promise without a
/// declaration"). Eighteen merges in a row, each of two parents that
/// meet again one commit back: the walk of thirty-six steps to the
/// first commit folds by node under the promise, where history by
/// history 2^18 walks lead there. Under a mount's name beside a
/// second source the frontier bound refused that walk (0.79.0).
#[test]
fn a_history_mounted_by_name_keeps_its_promise() {
    let dir = std::env::temp_dir().join(format!("quarb-walkforms-{}-history", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .env("GIT_AUTHOR_NAME", "Ada")
            .env("GIT_AUTHOR_EMAIL", "ada@example.org")
            .env("GIT_COMMITTER_NAME", "Ada")
            .env("GIT_COMMITTER_EMAIL", "ada@example.org")
            .env("GIT_AUTHOR_DATE", "2020-01-01T00:00:00Z")
            .env("GIT_COMMITTER_DATE", "2020-01-01T00:00:00Z")
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["commit", "-q", "--allow-empty", "-m", "book 0"]);
    for i in 1..=18 {
        git(&["checkout", "-q", "-b", "side"]);
        git(&["commit", "-q", "--allow-empty", "-m", &format!("side {i}")]);
        git(&["checkout", "-q", "main"]);
        git(&["commit", "-q", "--allow-empty", "-m", &format!("book {i}")]);
        git(&[
            "merge",
            "-q",
            "--no-ff",
            "-m",
            &format!("merge {i}"),
            "side",
        ]);
        git(&["branch", "-q", "-D", "side"]);
    }
    std::fs::write(dir.join("notes.json"), r#"{"note": "Iliad"}"#).unwrap();
    let qua = |args: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
            .env("QUARB_LOCALE", "C")
            .current_dir(&dir)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    let walk = r#"/commits/*[::subject = "merge 18"](->parent){36} @| collapse | ::subject"#;
    assert_eq!(qua(&[walk, "git:repo"]), "book 0");
    assert_eq!(
        qua(&[&format!("/r{walk}"), "r=git:repo", "n=notes.json"]),
        "book 0"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A graph of two links, `p` in the table `pe` and `u` in `ue`, with
/// three models: one that promises nothing, one that promises `p`
/// acyclic, one that promises both.
fn two_links(tag: &str, nodes: &[&str], pe: &[(&str, &str)], ue: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-walkforms-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let rows = |edges: &[(&str, &str)]| {
        edges
            .iter()
            .map(|(a, b)| format!(r#"{{"from": "{a}", "to": "{b}"}}"#))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let names: Vec<String> = nodes
        .iter()
        .map(|n| format!(r#"{{"name": "{n}"}}"#))
        .collect();
    std::fs::write(
        dir.join("g.json"),
        format!(
            r#"{{"nodes": [{}], "pe": [{}], "ue": [{}]}}"#,
            names.join(", "),
            rows(pe),
            rows(ue)
        ),
    )
    .unwrap();
    let refs = "ref /pe/*::from --> /nodes/*[::name = $];\n\
                ref /pe/*::to --> /nodes/*[::name = $];\n\
                ref /ue/*::from --> /nodes/*[::name = $];\n\
                ref /ue/*::to --> /nodes/*[::name = $];\n";
    let model = |p: &str, u: &str| {
        format!("{refs}edge /pe/*: ::from -- ::to as p{p};\nedge /ue/*: ::from -- ::to as u{u};\n")
    };
    std::fs::write(dir.join("plain.model"), model("", "")).unwrap();
    std::fs::write(dir.join("p.model"), model(" acyclic", "")).unwrap();
    std::fs::write(dir.join("both.model"), model(" acyclic", " acyclic")).unwrap();
    dir
}

/// The acyclic promise is of a link walked one way (spec: Model
/// Files, Acyclic links): a return that closes over a link with no
/// promise, over the promised link walked back, or to a node the walk
/// around the group reached over a link with none breaks no promise,
/// and the walk answers as under the model that promises nothing.
/// Each was refused "a cycle under the promise", naming a link the
/// data keeps acyclic (the review of 2026-12-17, fix F24; 0.79.0
/// too).
#[test]
fn a_return_over_a_step_with_no_promise_breaks_none() {
    // a diamond of p from A to D and on to E, and u from E back to B:
    // p has no cycle, and a walk over both returns to B
    let d = two_links(
        "oneway",
        &["A", "B", "C", "D", "E"],
        &[("A", "B"), ("A", "C"), ("B", "D"), ("C", "D"), ("D", "E")],
        &[("E", "B")],
    );
    let same = |query: &str| {
        let plain = lines(&d, "plain.model", query);
        assert_eq!(lines(&d, "p.model", query), plain, "{query}");
        plain
    };
    // a link with no promise closes the return: the way by C goes on
    // to B, by the label and by the wildcard, which is folded by node
    // and round until it meets `u`
    for query in [
        format!("{FROM_A}(->p|->u){{4}} | ::name"),
        format!("{FROM_A}(->p|->u){{4}} @| collapse | ::name"),
        format!("{FROM_A}(->*){{4}} @| collapse | ::name"),
    ] {
        assert_eq!(same(&query), ["B"], "{query}");
    }
    same(&format!("{FROM_A}(->*){{1;5}} @| collapse | ::name"));
    same(&format!("{FROM_A}(->*)+! | ::name"));
    // the promised link walked back: every edge returns in two steps
    assert_eq!(
        same(&format!("{FROM_A}(->p|<-p){{2}} @| collapse | ::name")),
        ["D"]
    );
    same(&format!("{FROM_A}(--p){{1;3}} @| collapse | ::name"));
    // walked backward alone the link is under its promise
    assert_eq!(
        same(&format!(
            r#"/nodes/*[::name = "E"](<-p){{3}} @| collapse | ::name"#
        )),
        ["A"]
    );
    // The walk around the group came by a link with no promise: the
    // node the promised walk meets was visited over `u`.
    let w = two_links(
        "around",
        &["A", "B", "C"],
        &[("A", "B"), ("B", "C")],
        &[("B", "A")],
    );
    let from_b = r#"/nodes/*[::name = "B"]"#;
    let query = format!("{from_b}(->u(->p)+){{1}} | ::name");
    assert_eq!(lines(&w, "plain.model", &query), [""; 0], "{query}");
    assert_eq!(lines(&w, "p.model", &query), [""; 0], "{query}");
    assert_eq!(
        lines(&w, "p.model", &format!("{from_b}->u(->p)+ | ::name")),
        ["B", "C"]
    );
    // Two promised links that close a return between them stay a
    // refusal (whether each promise is of its own link is an open
    // ruling, 2026-12-18): it names the link the return closes over.
    let e = refused(
        &w,
        &[],
        "both.model",
        &format!("{FROM_A}(->p|->u){{2}} | ::name"),
    );
    assert!(
        e.contains("a cycle under the promise 'edge /ue/*: ::from -- ::to as u acyclic'"),
        "{e}"
    );
    assert!(
        e.contains("the walk from /nodes/1 returns to /nodes/1 after 2 steps"),
        "{e}"
    );
}

/// A group's guard is asked of a walk once, with the walk's own
/// counters: "One sequence of edges that divides between nested
/// repetitions in more than one way is one walk and one thread, and
/// its counters are those of the division with the fewest outer
/// repetitions" (spec, Def. Walk). Over the chain A, B, C, D the
/// walk to C under `((->x){1;2}){1;2}` is one repetition of two
/// steps or two of one, and its `$iter` is 1. The guard was asked of
/// each division, so `[$iter = 2]` kept C by the second, a round
/// that is not the walk's. (The review of 2026-12-17, graph B5.)
#[test]
fn a_guard_is_asked_of_a_walk_and_not_of_each_division() {
    let d = fixture(
        "divisions",
        &[("A", "B", 10), ("B", "C", 10), ("C", "D", 10)],
    );
    let run = |q: &str| lines(&d, "plain.model", &format!("{FROM_A}{q}"));
    let facts = " | %(n = ::name; i = $iter; s = $steps)";
    // the walks and their counters, as before
    assert_eq!(
        run(&format!("((->x){{1;2}}){{1;2}}{facts}")),
        [
            r#"%(n = "B"; i = 1; s = 1)"#,
            r#"%(n = "C"; i = 1; s = 2)"#,
            r#"%(n = "D"; i = 2; s = 3)"#,
        ]
    );
    // the guard reads those counters
    assert_eq!(
        run(&format!("((->x){{1;2}}){{1;2}}[$iter = 2]{facts}")),
        [r#"%(n = "D"; i = 2; s = 3)"#]
    );
    assert_eq!(
        run(&format!("((->x){{1;2}}){{1;2}}[$iter = 1]{facts}")),
        [r#"%(n = "B"; i = 1; s = 1)"#, r#"%(n = "C"; i = 1; s = 2)"#]
    );
    // and answers as the same condition after a pipe does
    for guard in ["$iter = 1", "$iter = 2", "$iter > 1", "$steps = 2"] {
        assert_eq!(
            run(&format!("((->x){{1;2}}){{1;2}}[{guard}]::name")),
            run(&format!("((->x){{1;2}}){{1;2}} | [{guard}] | ::name")),
            "{guard}"
        );
        assert_eq!(
            run(&format!("((->x)+)+[{guard}]::name")),
            run(&format!("((->x)+)+ | [{guard}] | ::name")),
            "{guard}"
        );
    }
    // every walk of `((->x)+)+` is one repetition at the fewest
    assert!(run("((->x)+)+[$iter > 1]::name").is_empty());
    // a floor of two: the division of two repetitions is the fewest
    // that answers, and the guard reads it
    assert_eq!(
        run(&format!("((->x){{1;2}}){{2}}[$iter = 2]{facts}")),
        [r#"%(n = "C"; i = 2; s = 2)"#, r#"%(n = "D"; i = 2; s = 3)"#]
    );
    // under the proximal reach: the nearest walk the guard admits
    assert_eq!(run("((->x){1;2}){1;2}[$iter = 2]?::name"), ["D"]);
    // without a guard the reach is as it was
    assert_eq!(run("((->x)+)+!::name"), ["D"]);
    assert_eq!(run("((->x)+)+?::name"), ["B", "C", "D"]);
}
