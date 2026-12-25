//! Two small cases of the text reading's anatomy (the review of
//! 2026-12-17, text B14 and B17).
//!
//! A bibliography entry answers the anatomy every node answers
//! (Readings, The Vocabulary: "The bare projection (`::`) of any node
//! is the flattened prose of its subtree … (`::text` answers the
//! same)"; "`::grammata` is the body"): until 0.80 its campi were
//! asked first for every name, and `::text`, `::grammata` and
//! `::body` were null.
//!
//! An ordered list's `start` at the top of the integer's range numbers
//! its first item and no item after it: the sum wrapped to the lowest
//! integer.
//!
//! Every value held here is what the tool printed when the work was
//! built.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-anatomy-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("b1.tex"),
        "\\documentclass{article}\n\\begin{document}\nSee \\cite{homer}.\n\
         \\begin{thebibliography}{9}\n\\bibitem{homer} Homer. \\emph{Iliad}. Oxford, 1920.\n\
         \\end{thebibliography}\n\\end{document}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("h6.html"),
        "<ol start=\"9223372036854775807\"><li>alpha</li><li>beta</li></ol>\n\
         <ol start=\"7\"><li>gamma</li><li>delta</li></ol>\n",
    )
    .unwrap();
    dir
}

/// Standard output folded to one line; after it, behind ` !! `, what
/// standard error says.
fn qua(dir: &Path, query: &str, source: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .current_dir(dir)
        .args([query, source])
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

fn held(dir: &Path, pairs: &[(&str, &str, &str)]) {
    let mut wrong = Vec::new();
    for (query, source, want) in pairs {
        let got = qua(dir, query, source);
        if got != *want {
            wrong.push(format!(
                "{query}  {source}\n    got:  {got}\n    want: {want}"
            ));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn a_bibliography_entry_answers_the_anatomy() {
    let d = fixture("bib");
    held(
        &d,
        &[
            (
                "//bib | %(::onym; a = ::; b = ::text; c = ::grammata; d = ::body)",
                "text:b1.tex",
                "%(onym = \"homer\"; a = \"Homer. Iliad. Oxford, 1920.\"; b = \"Homer. Iliad. Oxford, 1920.\"; c = \"Homer. Iliad. Oxford, 1920.\"; d = \"Homer. Iliad. Oxford, 1920.\")",
            ),
            (
                "//bib | %(::onym; ::taxis; ::hypograph)",
                "text:b1.tex",
                "%(onym = \"homer\"; taxis = null; hypograph = null)",
            ),
        ],
    );
}

#[test]
fn a_start_at_the_top_of_the_range_numbers_no_item_past_it() {
    let d = fixture("start");
    held(
        &d,
        &[(
            "//ordered-item | %(::taxis; t = ::)",
            "text:h6.html",
            "%(taxis = 9223372036854775807; t = \"alpha\") %(taxis = null; t = \"beta\") %(taxis = 7; t = \"gamma\") %(taxis = 8; t = \"delta\")",
        )],
    );
}

/// A citation is a mark wherever it stands (the Readings, Citations:
/// "A `cit` node is the citation mark (... markdown's pandoc-style
/// bracketed `[@key]` ...)", with no word on the block it stands in).
/// Until 0.80 the Markdown reader scanned a paragraph and a heading
/// alone, so a citation in a tight list item and in a table's cell
/// was plain text (the review of 2026-12-17, text W4).
#[test]
fn a_markdown_citation_is_a_mark_in_an_item_and_a_cell() {
    let d = fixture("cit");
    std::fs::write(
        d.join("m2.md"),
        "See [@homer, I.1] in a paragraph.\n\n- see [@homer, I.2] in a tight item\n- another\n\n\
         | Work | Source |\n|------|--------|\n| Iliad | [@homer, I.3] |\n",
    )
    .unwrap();
    held(
        &d,
        &[
            (
                r"//cit | %(::target; ::locator; p = (\*[1]:name))",
                "text:m2.md",
                "%(target = \"homer\"; locator = \"I.1\"; p = \"paragraph\") \
                 %(target = \"homer\"; locator = \"I.2\"; p = \"unordered-item\") \
                 %(target = \"homer\"; locator = \"I.3\"; p = \"unordered-item\")",
            ),
            ("//cit @| count", "text:m2.md", "3"),
            // the texts are as written
            (
                "//unordered-item[1]::text",
                "text:m2.md",
                "see [@homer, I.2] in a tight item",
            ),
            (
                "//*<cell> | ::text",
                "text:m2.md",
                "Work: Iliad Source: [@homer, I.3]",
            ),
        ],
    );
}

/// The writer places a block's code spans and links from where the
/// block's own text starts in its prose, which is where the reading
/// counts them from: after the lemma. Where a cell's whole text also
/// stands in its lemma (the cell `x` under the column `x`), the
/// writer searched the prose for the text and took the first place,
/// so the cell's code was written as plain words (the review of
/// 2026-12-17, text W8).
#[test]
fn a_cell_that_repeats_its_column_keeps_its_code() {
    let dir = std::env::temp_dir().join(format!("quarb-text-w8-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("k3.md"),
        "| x | Work |\n|---|------|\n| `x` | the `Work` |\n| [x](http://example.org/x) | plain |\n",
    )
    .unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(&dir)
        .args(["^ | markdown", "text:k3.md"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert_eq!(
        (
            String::from_utf8_lossy(&out.stdout).trim_end().to_string(),
            String::from_utf8_lossy(&out.stderr).trim_end().to_string()
        ),
        (
            "| x | Work |\n|---|---|\n| `x` | the `Work` |\n| [x](http://example.org/x) | plain |"
                .to_string(),
            String::new()
        )
    );
}
