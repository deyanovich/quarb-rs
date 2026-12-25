//! The mount string's reader refuses a word and a colon that is
//! neither a reading nor a source this build opens (the user's
//! ruling of 2026-12-01: never a file's name). What the build opens
//! is one list, `OPENER_WORDS`; this holds it against the words the
//! openers themselves test for, so that a scheme added to the
//! dispatch and not to the list fails here and is not refused at the
//! door.

use std::collections::BTreeSet;

/// Every `starts_with("WORD:…")` and `strip_prefix("WORD:…")` of a
/// source file's code (its tests left out).
fn tested_words(source: &str) -> BTreeSet<String> {
    let code = source.split("#[cfg(test)]").next().unwrap_or(source);
    let mut words = BTreeSet::new();
    for call in ["starts_with(\"", "strip_prefix(\""] {
        for (at, _) in code.match_indices(call) {
            let rest = &code[at + call.len()..];
            let Some((word, _)) = rest.split_once(':') else {
                continue;
            };
            let mut chars = word.chars();
            let scheme = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
                && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'));
            if scheme && word.len() < 24 {
                words.insert(word.to_string());
            }
        }
    }
    words
}

#[test]
fn every_word_the_openers_test_for_is_known_at_the_door() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut unknown = Vec::new();
    for file in [
        "quarb-open/src/lib.rs",
        "quarb-open/src/offline.rs",
        "qua/src/lib.rs",
    ] {
        let source = std::fs::read_to_string(root.join(file)).unwrap();
        for word in tested_words(&source) {
            let known = quarb::source::READINGS.contains(&word.as_str())
                || qua::OPENER_WORDS.contains(&word.as_str())
                || matches!(word.as_str(), "http" | "https" | "file");
            if !known {
                unknown.push(format!("{file}: {word}"));
            }
        }
    }
    assert!(
        unknown.is_empty(),
        "words the openers test for that the door would refuse (add them to \
         quarb_open::OPENER_WORDS): {unknown:?}"
    );
    // and the door takes each as a source of its own
    for word in qua::OPENER_WORDS {
        let read = qua::read_mount_string(&format!("x={word}:target")).unwrap();
        assert_eq!(read.name.as_deref(), Some("x"), "{word}");
        assert_eq!(read.target.raw(), format!("{word}:target"));
    }
    let e = qua::read_mount_string("zzz:target")
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("'zzz:' is no reading and no source this build opens"),
        "{e}"
    );
}

/// Every `WORD://` the openers test for is a server's address, and
/// the offline switch knows it: a scheme added to the dispatch and
/// not to the switch's table would be opened under `QUARB_OFFLINE=1`,
/// which promises that nothing on the network is reached. (The TLS
/// schemes of FalkorDB and ArangoDB were in neither, so the door read
/// them as file names; adding them to the dispatch alone would have
/// let them through the switch.)
#[test]
fn every_address_the_openers_test_for_is_held_by_the_offline_switch() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut open = Vec::new();
    for file in ["quarb-open/src/lib.rs", "qua/src/lib.rs"] {
        let source = std::fs::read_to_string(root.join(file)).unwrap();
        let code = source.split("#[cfg(test)]").next().unwrap_or(&source);
        for word in tested_words(code) {
            let prefix = format!("{word}://");
            if !code.contains(&format!("\"{prefix}\"")) {
                continue;
            }
            if quarb_open::offline::reach(&format!("{prefix}db.example/x")).is_none() {
                open.push(format!("{file}: {prefix}"));
            }
        }
    }
    assert!(
        open.is_empty(),
        "addresses the openers connect to that the offline switch lets through (add them to \
         quarb_open::offline::OUTSIDE): {open:?}"
    );
    // the three TLS schemes of the graph stores, by name
    for target in [
        "neo4j+s://db.example/movies",
        "falkors://db.example/g",
        "arango+s://db.example/db",
    ] {
        assert!(quarb_open::offline::reach(target).is_some(), "{target}");
        let read = qua::read_mount_string(&format!("g={target}")).unwrap();
        assert_eq!(read.target.raw(), target);
    }
}
