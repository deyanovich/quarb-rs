//! A windowed push keeps where its answer was read, whichever way the
//! engine computes it (spec: Provenance of a Value). Until 0.80 a lone
//! reducer over the window was answered by a kernel in one pass with
//! no origin, so `.t@[..0](sum)` had an empty provenance where the
//! same push written `.t@[..0](sum + 0)` has the rows read (the review
//! of 2026-12-17, commands-stdlib W1). A run that asks for no origins
//! keeps the one pass, and its answers are the same.
//!
//! Every value held here is what the tool printed when the work was
//! built.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-window-prov-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("nums.json"),
        r#"{"rows":[{"n":3},{"n":5},{"n":7}]}"#,
    )
    .unwrap();
    dir
}

/// Standard output folded to one line; after it, behind ` !! `, what
/// standard error says.
fn qua(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .current_dir(dir)
        .arg("--reproducible")
        .args(args)
        .arg("nums.json")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let fold = |b: &[u8]| {
        String::from_utf8_lossy(b)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let (o, e) = (fold(&out.stdout), fold(&out.stderr));
    if e.is_empty() {
        o
    } else {
        format!("{o} !! {e}")
    }
}

#[test]
fn a_reducer_alone_in_the_window_keeps_its_origins() {
    let d = fixture("kernel");
    let mut wrong = Vec::new();
    for (args, want) in [
        (
            vec!["/rows/*::n | .t@[..0](sum) | $.t:%provenance:text"],
            "?nums:/rows/1::n \
             ?nums:/rows/1::n;\
             nums:/rows/2::n \
             ?nums:/rows/1::n;\
             nums:/rows/2::n;\
             nums:/rows/3::n",
        ),
        (
            vec!["/rows/*::n | .t@[..0](sum + 0) | $.t:%provenance:text"],
            "?nums:/rows/1::n \
             ?nums:/rows/1::n;\
             nums:/rows/2::n \
             ?nums:/rows/1::n;\
             nums:/rows/2::n;\
             nums:/rows/3::n",
        ),
        (
            vec!["/rows/*::n | .t@[-1..0](max) | $.t:%provenance:text"],
            "?nums:/rows/1::n \
             ?nums:/rows/2::n \
             ?nums:/rows/3::n",
        ),
        (
            vec!["/rows/*::n | .t@[..0](sum) | $.t:%origin"],
            "%(id = 2; command = 0) %(id = 2; command = 0) %(id = 2; command = 0)",
        ),
        (
            vec!["--prov", "/rows/*::n | .t@[-1..0](max) | $.t"],
            "3 nums:/rows/1::n \
             5 nums:/rows/2::n \
             7 nums:/rows/3::n",
        ),
        // the answers, with no origin asked
        (vec!["/rows/*::n | .t@[..0](sum) | $.t"], "3 8 15"),
        (vec!["/rows/*::n | .t@[-1..0](max) | $.t"], "3 5 7"),
    ] {
        let got = qua(&d, &args);
        if got != want {
            wrong.push(format!("{args:?}\n    got:  {got}\n    want: {want}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}
