//! The `sklearn:` command library (scikit-learn through an embedded
//! Python): rows with their labels through PCA and k-means, documents
//! through tf-idf and a topic model, the synopsis at the gate and the
//! requirement refused by name. Built only with `--features sklearn`;
//! the model tests run where scikit-learn imports.
#![cfg(feature = "sklearn")]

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
            {"book":"a","x":0,"y":0},{"book":"b","x":0.1,"y":0.1},
            {"book":"c","x":5,"y":5},{"book":"d","x":5.1,"y":4.9}],
          "docs":[
            {"book":"sea","text":"the ship sailed the sea and the sea was wide"},
            {"book":"field","text":"the horse ran over the field and the field was green"}]}"#,
    )
    .unwrap()
}

fn run(q: &str) -> quarb::Result<Vec<String>> {
    let run = quarb::Run {
        libraries: vec![Arc::new(quarb_lib_sklearn::Sklearn)],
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
    quarb_lib_sklearn::Sklearn.available().is_ok()
}

#[test]
fn the_synopsis_is_checked_before_the_run() {
    let _one_at_a_time = python();
    let e = refuse("/rows/* @| sklearn:pca(-n)");
    assert!(e.contains("takes a value"), "{e}");
    let e = refuse("/rows/* @| sklearn:kmeans(--k=2)");
    assert!(
        e.contains("has no option '--k'") && e.contains("-k|--n-clusters="),
        "{e}"
    );
    // A module of the package is no command: the gate says so.
    let e = refuse("/rows/* @| sklearn:svm");
    assert!(
        e.contains("is a module of sklearn") && e.contains("svm.<name>"),
        "{e}"
    );
}

#[test]
fn the_requirement_is_refused_by_name_where_it_is_missing() {
    let _one_at_a_time = python();
    if installed() {
        return;
    }
    let e = refuse("/rows/* @| sklearn:pca");
    assert!(
        e.contains("library 'sklearn' is not usable here") && e.contains("scikit-learn"),
        "{e}"
    );
}

#[test]
fn rows_project_and_cluster_with_their_labels() {
    let _one_at_a_time = python();
    if !installed() {
        eprintln!("scikit-learn not importable; skipping");
        return;
    }
    // book is the label, x and y the columns.
    let r = run("/rows/* | %(::book; ::x; ::y) @| sklearn:kmeans(-k=2) | %(l = :label; c = :cluster) @| json").unwrap();
    assert_eq!(
        r,
        vec![r#"[{"l": "a", "c": 1}, {"l": "b", "c": 1}, {"l": "c", "c": 2}, {"l": "d", "c": 2}]"#]
    );
    let r =
        run("/rows/* | %(::book; ::x; ::y) @| sklearn:pca(-n=1 --digits=3) | :label @| join(\"\")")
            .unwrap();
    assert_eq!(r, vec!["abcd"]);
    let r =
        run("/rows/* | %(::book; ::x; ::y) @| sklearn:pca(--variance --digits=3) @| [1]").unwrap();
    assert!(r[0].starts_with("0.99") || r[0] == "1.0", "{r:?}");
    let r = run("/rows/* | %(::book; ::x; ::y) @| sklearn:silhouette(-k=2 --digits=2)").unwrap();
    assert!(r[0].starts_with("0.9"), "{r:?}");
}

#[test]
fn documents_give_their_terms_and_topics() {
    let _one_at_a_time = python();
    if !installed() {
        return;
    }
    // A document record: the `text` field is the text, the first
    // other text field the label.
    let r =
        run("/docs/* | %(::book; ::text) @| sklearn:tfidf(--top=1 --stop-words=english) | :label")
            .unwrap();
    assert_eq!(r, vec!["sea", "field"]);
    let r = run(
        "/docs/* | %(::book; ::text) @| sklearn:nmf(-n=2 --top=2 --stop-words=english) | :topic",
    )
    .unwrap();
    assert_eq!(r, vec!["1", "2"]);
    let r = run("/docs/* | %(::book; ::text) @| sklearn:nmf(-n=2 --documents --stop-words=english) | :label").unwrap();
    assert_eq!(r, vec!["sea", "field"]);
}

/// Where neither package is installed the line names the library's
/// own package, the one its remedy installs. With numpy asked first
/// it read "the Python package numpy is not importable (…); install
/// it: pip install scikit-learn" (met on the hosted wheel installed alone,
/// 2026-11-23). Both packages are hidden behind stubs that fail as a
/// missing module does, so the test holds where they are installed.
#[test]
fn a_bare_python_is_told_the_librarys_own_package() {
    let _one_at_a_time = python();
    let dir = std::env::temp_dir().join(format!("quarb-sklearn-bare-{}", std::process::id()));
    for m in ["numpy", "sklearn"] {
        std::fs::create_dir_all(dir.join(m)).unwrap();
        std::fs::write(
            dir.join(m).join("__init__.py"),
            format!("raise ModuleNotFoundError(\"No module named '{m}'\")\n"),
        )
        .unwrap();
    }
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .arg("= @(1; 2; 3) | sklearn:scale")
        .env("PYTHONPATH", &dir)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).ok();
    let e = String::from_utf8_lossy(&out.stderr);
    assert!(
        e.contains(
            "library 'sklearn' is not usable here: the Python package sklearn is not importable"
        ) && e.contains("install it: pip install scikit-learn")
            && !e.contains("package numpy"),
        "{e}"
    );
}
