//! The note of a renamed kind is given whichever document of a
//! directory answers for it first. Each reader's root answers "the
//! trait under the key the engine reads for a renamed kind", and a
//! mount gathers the answers of every source it holds; the layer
//! that grafts a directory's documents took the first document that
//! answered, alone. So beside a text file a JSON document's
//! `<array>` was not told: a directory of `a.txt` and `b.json`
//! answered 0 with no word, one of `a.json` and `z.txt` with the
//! warning (the review of 2026-12-17, adapters W5).

use std::path::{Path, PathBuf};

fn fixture(tag: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-renamed-kind-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    dir
}

/// Standard output and standard error, each without its last line
/// end.
fn qua(dir: &Path, args: &[&str]) -> (String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim_end().to_string(),
        String::from_utf8_lossy(&out.stderr).trim_end().to_string(),
    )
}

const TOLD: &str = "warning KIND_RENAMED (//*<array>): no node of this source carries the trait \
                    'array': a list node carries 'list' since 0.79 ('<list>', and ':kind' \
                    answers \"list\"). Spell it another way: qua man KIND_RENAMED";

#[test]
fn the_note_does_not_depend_on_which_document_comes_first() {
    for (tag, files) in [
        (
            "text-first",
            [("a.txt", "Sing, goddess.\n"), ("b.json", "[1, 2]")],
        ),
        (
            "json-first",
            [("a.json", "[1, 2]"), ("z.txt", "Sing, goddess.\n")],
        ),
    ] {
        let d = fixture(tag, &files);
        assert_eq!(
            qua(&d, &["--graft", "//*<array> @| count", "."]),
            ("0".to_string(), TOLD.to_string()),
            "{tag}"
        );
        // the name the kind bears now is told nothing
        assert_eq!(
            qua(&d, &["--graft", "//*<list> @| count", "."]),
            ("1".to_string(), String::new()),
            "{tag}"
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}

/// A trait that a node of the source carries where the query asks
/// for it is a right word there, and the note stays silent. A JSON
/// document's list left `array` with 0.79, and a JavaScript file
/// beside it has an `array` of its own, its literal's kind: the step
/// reached it and was told all the same that "no node of this source
/// carries the trait". Found by lang on 2026-12-24 over an object
/// store, whose stored objects carry `object` beside the keyed
/// container of a JSON file grafted under them: `//*<object> @|
/// count` answered 3 under the note.
#[test]
fn a_trait_that_a_node_carries_is_not_told() {
    let d = fixture(
        "carried",
        &[
            ("a.json", r#"{"k": [1, 2], "o": {"a": 1}}"#),
            ("b.js", "const x = [1, 2];\n"),
        ],
    );
    assert_eq!(
        qua(&d, &["--graft", "//*<array> @| count", "."]),
        ("1".to_string(), String::new())
    );
    // a predicate after the trait filters what the trait reached
    assert_eq!(
        qua(
            &d,
            &["--graft", "//*<array>[:name = \"none\"] @| count", "."]
        ),
        ("0".to_string(), String::new())
    );
    // the keyed container's old word is carried by no node here,
    // and a clause that negates the list's old word is asked the
    // same thing as one that names it
    let (out, err) = qua(&d, &["--graft", "//*<object> @| count", "."]);
    assert_eq!(out, "0");
    assert_eq!(
        err,
        "warning KIND_RENAMED (//*<object>): no node of this source carries the trait \
         'object': a container that holds its members under names carries no trait since \
         0.80 ('<!*>' selects it, and ':kind' answers \"node\"). Spell it another way: qua \
         man KIND_RENAMED"
    );
    assert_eq!(
        qua(&d, &["--graft", "//*<!array> @| count", "."]).1,
        String::new()
    );
    // with no node that carries it the note is told, as before
    std::fs::remove_file(d.join("b.js")).unwrap();
    assert_eq!(
        qua(&d, &["--graft", "//*<array> @| count", "."]),
        ("0".to_string(), TOLD.to_string())
    );
    let _ = std::fs::remove_dir_all(&d);
}
