//! `quai --run` on a cell that closes in `@| pretty` prints the text
//! table, as the prompt and `qua` do. It printed the HTML grid the
//! browser hosts draw (the review of 2026-12-17, frontends B13).
use std::path::{Path, PathBuf};
use std::process::Command;

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quai-run-pretty-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("works.json"),
        r#"{"works": [{"title": "Iliad", "price": 12.5}, {"title": "Odyssey", "price": 9}]}"#,
    )
    .unwrap();
    dir
}

fn run(dir: &Path, text: &str) -> (String, String, Option<i32>) {
    std::fs::write(dir.join("shelf.quai"), text).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_quai"))
        .args(["--run", "shelf.quai", "works.json"])
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("QUARB_LOCALE", "C")
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code(),
    )
}

#[test]
fn a_cell_that_closes_in_pretty_prints_the_text_table() {
    let dir = scratch("table");
    let (out, err, code) = run(
        &dir,
        "The prices:\n\n    /works/* | %(::title; ::price) @| pretty\n",
    );
    assert_eq!((err.as_str(), code), ("", Some(0)), "{out}");
    assert!(!out.contains('<'), "{out}");
    assert_eq!(
        out,
        "&1  /works/* | %(::title; ::price) @| pretty\n    title    price\n    -------  -----\n    \
         Iliad     12.5\n    Odyssey    9\n\n"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
