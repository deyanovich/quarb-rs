//! `sort` orders nodes in document order, and "the non-tree nodes
//! follow the tree in the order the adapter presents them" (spec:
//! Document Order). Every node outside the tree had one place, so
//! what stands under two of them sorted by its place under its own:
//! the first paragraphs of two notes before their second ones (the
//! review of 2026-12-17, graph B13).

use std::path::{Path, PathBuf};

const NOTES: &str = "Sing, goddess.[^a] The wrath of Achilles.[^b]\n\n\
[^a]: Of the Muse, first.\n\n    Of the Muse, second.\n\n\
[^b]: Of Peleus, first.\n\n    Of Peleus, second.\n";

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-outside-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("notes.md"), NOTES).unwrap();
    dir
}

fn qua(dir: &Path, query: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .args([query, "text:notes.md"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stderr), "", "{query}");
    String::from_utf8_lossy(&out.stdout).trim_end().to_string()
}

#[test]
fn the_paragraphs_of_two_notes_sort_note_by_note() {
    let d = fixture("notes");
    let walked = "Of the Muse, first.\nOf the Muse, second.\nOf Peleus, first.\nOf Peleus, second.";
    assert_eq!(qua(&d, "^\\*/paragraph | ::"), walked);
    assert_eq!(qua(&d, "^\\*/paragraph @| sort | ::"), walked);
    assert_eq!(qua(&d, "^\\*/paragraph @| reverse @| sort | ::"), walked);
    // the whole arbor, turned round and sorted, is the walk's order:
    // the tree first, then each note with what stands under it
    assert_eq!(
        qua(&d, "*//* @| reverse @| sort | ::"),
        qua(&d, "*//* | ::")
    );
    let _ = std::fs::remove_dir_all(&d);
}
