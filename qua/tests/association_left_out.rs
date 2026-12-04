//! An association and `zscore` say what they left out (lang's replay
//! of 2026-12-04 on pin dev-2d8ae671, D2). The specification, on
//! numbers: "A numeric command that left a text out as no number
//! says so when the run ends: a warning (NOT_NUMERIC) counts such
//! texts and shows the first." The reducers did (`sum`, `mean`,
//! `median`, `std`, `var`, `prod`, `percentile`); `corr`, `spearman`,
//! `cosine`, `delta`, `dp` and `zscore` answered null with nothing on
//! standard error. Since the canonical reading (0.77) a grouped
//! number is a text until a locale is named, so every scraped table
//! walks this path: `corr(::teu; ::quay)` over "5,200,000" answered
//! 0.996795557806511 on 0.76.0 and a silent null on the pin.

use std::path::{Path, PathBuf};

const PORTS: &str = "port,teu,quay\n\
Trieste,\"5,200,000\",2100\n\
Koper,\"1,040,000\",800\n\
Rijeka,\"300,000\",500\n\
Bar,\"90,000\",330\n";

/// One reading in five is a word; a null stands in another row.
const READINGS: &str = r#"[{"x": 1, "y": 2}, {"x": "unknown", "y": 3}, {"x": 2, "y": 4},
 {"x": null, "y": 9}, {"x": 3, "y": 7}]"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-leftout-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ports.csv"), PORTS).unwrap();
    std::fs::write(dir.join("readings.json"), READINGS).unwrap();
    dir
}

/// `qua` over a query and a file: standard output with its lines
/// joined by one space, and standard error trimmed.
fn qua(dir: &Path, query: &str, file: &str) -> (String, String) {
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
    (
        String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    )
}

#[test]
fn an_association_says_what_it_left_out() {
    let d = fixture("assoc");
    // the reducer's line, which stood, and the same line of each
    // association: one per command when the run ends
    for command in ["corr", "spearman", "cosine", "delta", "dp"] {
        let (out, err) = qua(&d, &format!("/* @| {command}(::teu; ::quay)"), "ports.csv");
        assert_eq!(out, "null", "{command}");
        assert_eq!(
            err,
            format!(
                "warning NOT_NUMERIC (pipeline): {command} reads numbers and quantities: 4 \
                 values are of another kind (the first: text \"5,200,000\") and were left out"
            ),
            "{command}"
        );
    }
    let (_, sum) = qua(&d, "/* @| sum(--of=::teu)", "ports.csv");
    assert_eq!(
        sum,
        "warning NOT_NUMERIC (pipeline): sum reads numbers and quantities: 4 values are of \
         another kind (the first: text \"5,200,000\") and were left out"
    );
    // every value that is no number is counted, on either side
    let (out, err) = qua(&d, "/* @| corr(::port; ::teu)", "ports.csv");
    assert_eq!(out, "null");
    assert_eq!(
        err,
        "warning NOT_NUMERIC (pipeline): corr reads numbers and quantities: 8 values are of \
         another kind (the first: text \"Trieste\") and were left out"
    );
    // the answer is of the pairs that are numbers; a null is no
    // value and is not counted
    let (out, err) = qua(&d, "/* @| corr(::x; ::y)", "readings.json");
    assert_eq!(out, "0.9933992677987828");
    assert_eq!(
        err,
        "warning NOT_NUMERIC (pipeline): corr reads numbers and quantities: 1 value is of \
         another kind (text \"unknown\") and was left out"
    );
    // numbers on both sides: no word
    let (out, err) = qua(&d, "/* @| corr(::quay; ::quay)", "ports.csv");
    assert_eq!((out.as_str(), err.as_str()), ("1.0", ""));
    // and the locale named, the answer of 0.76.0 with no word
    let (out, err) = qua(
        &d,
        "/* @| # | clean(--locale=\"en\") | corr(:teu; :quay)",
        "ports.csv",
    );
    assert_eq!(
        (out.as_str(), err.as_str()),
        ("0.996795557806511", ""),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn zscore_says_which_threads_answer_null() {
    let d = fixture("zscore");
    // a thread whose value is no number answers null, in the words
    // of a lone value
    let (out, err) = qua(&d, "/* | ::teu @| zscore", "ports.csv");
    assert_eq!(out, "null null null null");
    assert_eq!(
        err,
        "warning NOT_NUMERIC (pipeline): zscore takes a number or a quantity: 4 values are of \
         another kind (the first: text \"5,200,000\") and answer null"
    );
    // the rest are scored among themselves
    let (out, err) = qua(&d, "/* | ::x @| zscore", "readings.json");
    assert_eq!(out, "-1.224744871391589 null 0.0 null 1.224744871391589");
    assert_eq!(
        err,
        "warning NOT_NUMERIC (pipeline): zscore takes a number or a quantity: 1 value is of \
         another kind (text \"unknown\") and answers null"
    );
    // numbers alone: no word
    let (out, err) = qua(&d, "/* | ::quay @| zscore", "ports.csv");
    assert_eq!(
        out,
        "1.6804759380769847 -0.19071782594877984 -0.6225317714931871 -0.8672263406350178"
    );
    assert_eq!(err, "");
    // threads that stand on nodes with nothing projected have no
    // value to score: the line of `sum` and `cc` over such threads
    let (out, err) = qua(&d, "/* @| zscore", "ports.csv");
    assert_eq!(out, "null null null null");
    assert_eq!(
        err,
        "warning NOT_A_VALUE (pipeline): 'zscore' reads a value: 4 threads stand on a node with \
         nothing projected (the first: /row) and answer null; project the value first: ':: @| \
         zscore'. Spell it another way: qua man NOT_A_VALUE"
    );
    let _ = std::fs::remove_dir_all(&d);
}
