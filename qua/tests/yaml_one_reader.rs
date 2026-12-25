//! One reader of YAML, for a file, for `decode(yaml)` and for a
//! text's header (the review of 2026-12-17: values R3, B5 and W3,
//! adapters W1).
//!
//! The YAML page: "A key written `<<` over an alias is a merge key",
//! "A node's name is text, so such a key is the text it is written",
//! "a file that writes a key twice in one mapping is no YAML and is
//! refused". The reader had a second route, for a file with a key
//! that is a list or a mapping, and a header had a reader of its
//! own. Each read those sentences its own way.

use std::path::{Path, PathBuf};

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("qua-yaml-one-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(dir: &Path, query: &str, target: &str) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args([query, target])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).trim_end().to_string(),
        String::from_utf8_lossy(&out.stderr).trim_end().to_string(),
    )
}

fn answer(dir: &Path, query: &str, target: &str) -> String {
    let (ok, out, err) = run(dir, query, target);
    assert!(ok, "{query} over {target}: {err}");
    assert_eq!(err, "", "{query} over {target}");
    out
}

const NOTE: &str = "---\n0x1F: hex\nTrue: yes\n1.50: money\n~: nothing\ntitle: Iliad\n\
                    base: &b {x: 1}\nmerged:\n  <<: *b\n  y: 2\nfar: .inf\n---\n\n# Iliad\n\n\
                    Sing, goddess.\n";

/// The merge key is the plain scalar `<<`. Written in quotes it is a
/// text and names a member (values B5: the member was gone and its
/// fields were its parent's, where the same data as JSON keeps it).
#[test]
fn a_merge_key_in_quotes_names_a_member() {
    let d = scratch("merge");
    std::fs::write(
        d.join("ops.yaml"),
        "ops:\n  \"<<\": {name: shift left, arity: 2}\n  \">>\": {name: shift right, arity: 2}\n",
    )
    .unwrap();
    assert_eq!(answer(&d, "/ops/*:name", "ops.yaml"), "<<\n>>");
    std::fs::write(
        d.join("merge.yaml"),
        "base: &b\n  room: east\n  shelf: 3\nplain:\n  <<: *b\n  title: Iliad\nquoted:\n  \
         \"<<\": *b\n  title: Odyssey\nsingle:\n  '<<': {room: west}\n  title: Theogony\n",
    )
    .unwrap();
    assert_eq!(
        answer(&d, "/plain | %", "merge.yaml"),
        "%(title = \"Iliad\"; room = \"east\"; shelf = 3)"
    );
    assert_eq!(answer(&d, "/quoted/* | :name", "merge.yaml"), "<<\ntitle");
    assert_eq!(
        answer(&d, "/quoted/\"<<\" | %", "merge.yaml"),
        "%(room = \"east\"; shelf = 3)"
    );
    assert_eq!(answer(&d, "/single/* | :name", "merge.yaml"), "<<\ntitle");
}

/// A file with a key that is a list or a mapping is read as any
/// file: its other keys named as they are written, and a name
/// written twice the file's refusal, alone and in a stream (values
/// W3: it kept the last of the two, and spelled each key by its
/// type).
#[test]
fn a_key_that_is_a_list_leaves_the_file_its_rules() {
    let d = scratch("complex");
    std::fs::write(
        d.join("spelled.yaml"),
        "? [1, 2]\n: pair\n0x1F: a\nTrue: b\n~: c\n1.50: d\n",
    )
    .unwrap();
    assert_eq!(
        answer(&d, "/* | :name", "spelled.yaml"),
        "- 1\n- 2\n0x1F\nTrue\n~\n1.50"
    );
    std::fs::write(
        d.join("complex.yaml"),
        "? [1, 2]\n: pair\n\"31\": a\n31: b\n",
    )
    .unwrap();
    let (ok, _, err) = run(&d, "^ | json", "complex.yaml");
    assert!(!ok);
    assert_eq!(
        err,
        "error SOURCE_NOT_OPENED (mount): mount 'complex.yaml': parsing YAML: the keys \"31\" \
         and 31 of the mapping at the root are two keys in YAML, a text and the number it \
         spells, and one name here: the file is refused; rename one of the two. Check the \
         source: qua man SOURCE_NOT_OPENED"
    );
    std::fs::write(
        d.join("stream.yaml"),
        "a: 1\n---\n? [1, 2]\n: pair\n\"31\": a\n31: b\n",
    )
    .unwrap();
    let (ok, _, err) = run(&d, "^ | json", "stream.yaml");
    assert!(!ok);
    assert_eq!(
        err,
        "error SOURCE_NOT_OPENED (mount): mount 'stream.yaml': parsing YAML: the keys \"31\" \
         and 31 of the mapping at /2 are two keys in YAML, a text and the number it spells, \
         and one name here: the file is refused; rename one of the two. Check the source: qua \
         man SOURCE_NOT_OPENED"
    );
}

/// A Markdown header is read as a YAML file is (adapters W1): a key
/// is named by the text it is written as (`0x1F` was `31`, `True`
/// was `true`, `1.50` was `1.5`, `~` was `null`), and a merge key is
/// applied (it was a key `<<`). The values are YAML's as before, a
/// float that is no finite number among them.
#[test]
fn a_header_is_read_as_a_file_is() {
    let d = scratch("header");
    std::fs::write(d.join("note.md"), NOTE).unwrap();
    assert_eq!(
        answer(&d, "//meta | %(n = ::name; c = ::content)", "note.md"),
        "%(n = \"0x1F\"; c = \"hex\")\n\
         %(n = \"True\"; c = \"yes\")\n\
         %(n = \"1.50\"; c = \"money\")\n\
         %(n = \"~\"; c = \"nothing\")\n\
         %(n = \"base.x\"; c = \"1\")\n\
         %(n = \"merged.y\"; c = \"2\")\n\
         %(n = \"merged.x\"; c = \"1\")\n\
         %(n = \"far\"; c = \"inf\")"
    );
    assert_eq!(
        answer(&d, "^ | ::head", "text:note.md"),
        "%(\"0x1F\" = \"hex\"; True = \"yes\"; \"1.50\" = \"money\"; \"~\" = \"nothing\"; title \
         = \"Iliad\"; base = %(x = 1); merged = %(y = 2; x = 1); far = inf)"
    );
}

/// A header that writes the text `"31"` beside the number `31` has
/// two keys to YAML and one name here, as a file has (the user's
/// ruling AS247 of 2026-12-10), and is no header: the warning says
/// so in the words of the file's refusal. It was read with two
/// fields of one name.
#[test]
fn a_header_with_two_keys_of_one_name_is_told() {
    let d = scratch("one-name");
    std::fs::write(
        d.join("note.md"),
        "---\n\"31\": a\n31: b\n---\n# Book I\n\nSing, goddess.\n",
    )
    .unwrap();
    let told = "warning YAML_HEADER_UNREAD (mount): the YAML header is not read: its keys \
                \"31\" and 31 are two keys in YAML, a text and the number it spells, and one \
                name here (\"a\", \"b\"); the text is read with no header";
    assert_eq!(
        run(&d, "/html/head/* @| count", "note.md"),
        (true, "0".to_string(), told.to_string())
    );
    assert_eq!(
        run(&d, "^ | ::head", "text:note.md"),
        (true, "null".to_string(), told.to_string())
    );
}
