//! The `sp:` command library (scipy through an embedded Python):
//! the table rule (a list of records as a labelled matrix, a sample
//! per label, a table read by its entries), the one result shape of
//! the tests, the synopsis checked at the gate, and the requirement
//! refused by name. Built only with `--features scipy`; the
//! statistical tests run where scipy imports (PYTHONPATH may point at
//! it).
#![cfg(feature = "scipy")]

use quarb::library::CommandLibrary;
use quarb::{QueryResult, Value};
use std::sync::Arc;

/// One test at a time. Python refuses two threads that import modules
/// which import each other ("deadlock detected by _ModuleLock"), and
/// the scientific packages' submodules do; a test binary runs its
/// tests on threads of one process, each importing as it goes. (The
/// 0.76 candidate's gate went red on it once: scikit-learn's
/// `metrics._dist_metrics`, two tests importing at the same moment.)
static PYTHON: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn python() -> std::sync::MutexGuard<'static, ()> {
    PYTHON
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn doc() -> quarb_json::JsonAdapter {
    quarb_json::JsonAdapter::parse(
        r#"{"rows":[
            {"book":"a","century":"18","mean":51,"semi":16.7},
            {"book":"b","century":"18","mean":36.9,"semi":12.8},
            {"book":"c","century":"18","mean":26.2,"semi":8.7},
            {"book":"d","century":"19","mean":17.1,"semi":11.4},
            {"book":"e","century":"19","mean":16.1,"semi":13.3},
            {"book":"f","century":"19","mean":15.4,"semi":4.9}],
          "holes":[
            {"hp":130,"mpg":18},{"hp":165,"mpg":15},{"hp":null,"mpg":25},{"hp":150,"mpg":16},{"hp":90,"mpg":30}],
          "pairs":[
            {"a":"x","b":"y","d":0.6},{"a":"x","b":"z","d":1.4},{"a":"y","b":"z","d":1.3}]}"#,
    )
    .unwrap()
}

fn run(q: &str) -> quarb::Result<Vec<String>> {
    let run = quarb::Run {
        libraries: vec![Arc::new(quarb_lib_scipy::Scipy)],
        ..quarb::Run::ambient()
    };
    let out = quarb::Query::parse(q, &doc())?.run(&doc(), &run)?;
    Ok(match out.result {
        QueryResult::Values(vs) => vs.iter().map(Value::to_string).collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| format!("{n:?}")).collect(),
    })
}

fn refuse(q: &str) -> String {
    run(q).unwrap_err().to_string()
}

fn installed() -> bool {
    quarb_lib_scipy::Scipy.available().is_ok()
}

#[test]
fn the_synopsis_is_checked_before_the_run() {
    let _one_at_a_time = python();
    let e = refuse("/rows/* | ::mean @| sp:ttest(--tail=1)");
    assert!(
        e.contains("'sp:ttest' has no option '--tail'") && e.contains("--popmean="),
        "{e}"
    );
    let e = refuse("/rows/* | ::mean | sp:describe");
    assert!(e.contains("stands after the aggregation pipe"), "{e}");
    // A name the declared commands lack is looked for in scipy
    // itself; where scipy has none either, the refusal names the
    // package and its nearest names.
    let e = refuse("/rows/* | ::mean @| sp:median");
    assert!(e.contains("scipy has no 'median'"), "{e}");
    let e = refuse("/rows/* | ::mean @| sp:fcluster(-t)");
    assert!(e.contains("takes a value"), "{e}");
}

#[test]
fn a_stream_of_one_list_is_the_sample() {
    let _one_at_a_time = python();
    if !installed() {
        return;
    }
    let out = run("= @(1; 2; 3; 4; 5; 6) @| sp:describe(--digits=3)").unwrap();
    assert!(out[0].starts_with("%(nobs = 6; mean = 3.5;"), "{out:?}");
    // A table of several rows and columns is no sample.
    let e = refuse(r#"/rows/* | %(::mean; ::semi) @| sp:describe"#);
    assert!(e.contains("name the column"), "{e}");
}

#[test]
fn omit_drops_the_holes_pairwise() {
    let _one_at_a_time = python();
    if !installed() {
        return;
    }
    let with =
        run(r#"/holes/* | %(::hp; ::mpg) @| sp:pearsonr(--nan-policy=omit --digits=3)"#).unwrap();
    let filtered =
        run(r#"/holes/*[::hp != null] | %(::hp; ::mpg) @| sp:pearsonr(--digits=3)"#).unwrap();
    assert_eq!(with, filtered);
    assert!(with[0].starts_with("%(statistic = -0.9"), "{with:?}");
    let e = refuse(r#"/holes/* | %(::hp; ::mpg) @| sp:pearsonr"#);
    assert!(e.contains("--nan-policy=omit"), "{e}");
}

#[test]
fn the_requirement_is_refused_by_name_where_it_is_missing() {
    let _one_at_a_time = python();
    if installed() {
        return;
    }
    let e = refuse("/rows/* | ::mean @| sp:describe");
    assert!(
        e.contains("library 'sp' is not usable here") && e.contains("scipy"),
        "{e}"
    );
}

#[test]
fn a_sample_per_label_and_one_result_shape() {
    let _one_at_a_time = python();
    if !installed() {
        eprintln!("scipy not importable; skipping");
        return;
    }
    // One label and one value per record: a sample per label, in the
    // order the labels first appear. The century column is numeric
    // text, which reads as a number, so the label is spelled out.
    let r = run(r#"/rows/* | %(c = (::century = "18" ? "old" : "new"); v = ::mean) @| sp:mannwhitneyu(--digits=4)"#).unwrap();
    assert_eq!(r, vec!["%(statistic = 9.0; pvalue = 0.1)"]);
    let r = run(r#"/rows/* | %(c = (::century = "18" ? "old" : "new"); v = ::mean) @| sp:ttest(--digits=3)"#).unwrap();
    assert!(
        r[0].starts_with("%(statistic = 3.03; pvalue = 0.0387; df = 4.0)"),
        "{r:?}"
    );
    // Numeric text reads as a number: century and mean are the two
    // columns of the correlation.
    let r = run("/rows/* | %(::century; ::mean) @| sp:spearmanr(--digits=3)").unwrap();
    assert!(r[0].starts_with("%(statistic = -0.8"), "{r:?}");
    let r = run("/rows/* | %(::mean; ::semi) @| sp:linregress(--digits=3) | :slope").unwrap();
    assert_eq!(r.len(), 1);
    // The sample as numbers; the operand as the second sample.
    let r = run("/rows/* | ::mean @| sp:describe(--digits=3) | :nobs").unwrap();
    assert_eq!(r, vec!["6"]);
}

#[test]
fn a_hole_is_refused_by_name() {
    let _one_at_a_time = python();
    if !installed() {
        return;
    }
    let e = refuse(
        r#"/rows/* | %(c = (::century = "18" ? "old" : "new"); v = (::mean > 20 ? ::mean : null)) @| sp:kruskal"#,
    );
    assert!(e.contains("hole") || e.contains("null"), "{e}");
    let r = run(r#"/rows/* | %(c = (::century = "18" ? "old" : "new"); v = (::mean > 20 ? ::mean : null)) @| sp:kruskal(--nan-policy=omit --digits=3) | :pvalue"#).unwrap();
    assert_eq!(r.len(), 1);
}

#[test]
fn rows_cluster_and_pairs_read_by_position() {
    let _one_at_a_time = python();
    if !installed() {
        return;
    }
    let r = run("/rows/* | %(::book; ::mean; ::semi) @| sp:fcluster(-t=2 --method=ward) | :cluster @| join(\"\")").unwrap();
    assert_eq!(r, vec!["111222"]);
    let r =
        run("/rows/* | %(::book; ::mean; ::semi) @| sp:linkage(--method=single --digits=3) @| [1]")
            .unwrap();
    assert_eq!(
        r,
        vec!["%(a = @(\"d\"); b = @(\"e\"); distance = 2.15; size = 2)"]
    );
    // The pairs table by position: row, column, entry.
    let r = run("/pairs/* | %(::a; ::b; ::d) @| sp:leaves(--pairs) @| join(\" \")").unwrap();
    assert_eq!(r, vec!["z x y"]);
    let r = run("/pairs/* | %(::a; ::b; ::d) @| sp:linkage(--pairs --method=average) @| count")
        .unwrap();
    assert_eq!(r, vec!["2"]);
}

/// Where neither package is installed the line names the library's
/// own package, the one its remedy installs. With numpy asked first
/// it read "the Python package numpy is not importable (…); install
/// it: pip install scipy" (met on the hosted wheel installed alone,
/// 2026-11-23). Both packages are hidden behind stubs that fail as a
/// missing module does, so the test holds where they are installed.
#[test]
fn a_bare_python_is_told_the_librarys_own_package() {
    let _one_at_a_time = python();
    let dir = std::env::temp_dir().join(format!("quarb-sp-bare-{}", std::process::id()));
    for m in ["numpy", "scipy"] {
        std::fs::create_dir_all(dir.join(m)).unwrap();
        std::fs::write(
            dir.join(m).join("__init__.py"),
            format!("raise ModuleNotFoundError(\"No module named '{m}'\")\n"),
        )
        .unwrap();
    }
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .arg("= @(1; 2; 3) | sp:describe")
        .env("PYTHONPATH", &dir)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).ok();
    let e = String::from_utf8_lossy(&out.stderr);
    assert!(
        e.contains("library 'sp' is not usable here: the Python package scipy is not importable")
            && e.contains("install it: pip install scipy")
            && !e.contains("package numpy"),
        "{e}"
    );
}

/// One `qua man WORD`: what it printed, and whether it answered.
fn man(word: &str) -> (String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(["man", word])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let text = if out.status.success() {
        String::from_utf8_lossy(&out.stdout).trim_end().to_string()
    } else {
        String::from_utf8_lossy(&out.stderr).trim_end().to_string()
    };
    (text, out.status.success())
}

/// The library and its commands have a manual page, and an unknown
/// name lists what the library declares (spec: Command libraries).
/// (`man sp:describe` was "no command 'sp:describe'; the nearest:
/// describe": a wrapped library's command showed its signature only
/// through a refusal, and its defaults nowhere. The articles' review
/// of 2026-11-26, A33.)
#[test]
fn the_library_and_its_commands_have_a_manual_page() {
    let _one_at_a_time = python();
    // the library: its requirement, the commands it declares, and
    // what else answers under its prefix (no package is imported)
    let (page, ok) = man("sp");
    assert!(ok, "{page}");
    let lines: Vec<&str> = page.lines().collect();
    assert_eq!(lines[0], "sp — a command library (requires scipy)");
    assert!(
        lines[1].starts_with("  sp:describe ") && lines[1].contains("the sample described"),
        "{page}"
    );
    assert!(page.contains("\n  sp:spearmanr "), "{page}");
    assert_eq!(
        lines[lines.len() - 1],
        "  note      'man sp:NAME' prints a command's page; every other function of the package \
         scipy is a command under its own name, and its page is the signature the package \
         declares"
    );
    // a word that is no library is the inventory's to answer
    let (said, ok) = man("nosuchlib:x");
    assert!(!ok);
    assert!(said.contains("no command 'nosuchlib:x'"), "{said}");
    if !installed() {
        return;
    }
    // a declared command: its signature, its pipe, what its operands
    // and options say of themselves
    let (page, ok) = man("sp:spearmanr");
    assert!(ok, "{page}");
    assert_eq!(
        page,
        "sp:spearmanr — Spearman's rho with its p-value over two numeric columns\n  \
         synopsis  sp:spearmanr{table}(--alternative=x? --nan-policy=x? --digits=x?) → record \
         %(statistic; pvalue)\n  pipes     @|\n  operands  table: the table (the input)\n  \
         options   --alternative: two-sided (the default), less, greater; --nan-policy: omit \
         drops a null (a hole) from the sample; without it a hole refuses the command; \
         --digits: round every float in the result to this many significant digits\n  \
         library   sp (requires scipy)"
    );
    // a function of the package itself, by its own name: the
    // signature the package declares, its defaults with it
    let (page, ok) = man("sp:stats.gmean");
    assert!(ok, "{page}");
    assert!(page.starts_with("sp:stats.gmean — "), "{page}");
    assert!(page.contains("--axis: default 0"), "{page}");
    // a name neither has
    let (said, ok) = man("sp:nosuch");
    assert!(!ok);
    assert!(
        said.contains(
            "scipy has no 'nosuch'; the commands the library declares: describe, ttest, \
             mannwhitneyu"
        ),
        "{said}"
    );
    assert!(
        refuse("/rows/* @| sp:nosuch")
            .contains("scipy has no 'nosuch'; the commands the library declares: describe, ttest"),
    );
}

/// A stream's refusal names its item counted from one, as the matrix
/// counts its rows and every ordinal of the language counts (it
/// counted from zero: "item 2 (None)" for the third).
#[test]
fn a_null_in_the_stream_is_named_by_its_ordinal() {
    let _one_at_a_time = python();
    if !installed() {
        return;
    }
    let e = refuse("/holes/*::hp @| sp:describe");
    assert!(e.contains("item 3 (None) has no numeric reading"), "{e}");
}
