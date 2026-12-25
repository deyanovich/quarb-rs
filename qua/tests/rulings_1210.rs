//! The user's three rulings of 2026-12-10 (lang's relay of 07:46).
//!
//! AS244, "null": a command whose input is a table or a record
//! answers null to a null topic, the missing table or the missing
//! record, with no warning and the run going on, as a list command
//! does to the missing list (AS233). A value of another kind is
//! refused by kind as it was, and the aggregation pipe is untouched.
//! The inventory's on-null cell is the rule, and the last test here
//! holds every plain-pipe built-in to its cell.
//!
//! AS245: a YAML file that writes a key twice in one mapping is no
//! YAML ("mapping keys ... must be unique", YAML 1.2.2, 3.2.1) and
//! is refused, on every route, the refusal naming the key and its
//! path; keys are equal as YAML has them equal, `0x1F` beside `31`.
//! It was kept with its last value, or refused, or read with its
//! merge lost, by what else the file held. A key is named by the
//! text it is written as whatever else the file holds.
//!
//! AS246, "see AS245", as lang read it: the YAML header of a text
//! that writes a key twice is no header, as before, and the warning
//! YAML_HEADER_UNREAD says so at the mount.
//!
//! AS247, "names cast to strings then refuse duplicate keys": a
//! text key beside the same characters as a plain key, `"31"`
//! beside `31`, is two keys in YAML and one name here, and is
//! refused in a text of its own. (CBOR's side of it, and AS248, a
//! CBOR map that writes one key twice, are held by the CBOR
//! crate's own tests.) He may take it up again in 0.80.
//!
//! The expectations are what the build prints, read against the
//! rulings (the generator is
//! logs/wip-0790/new-tests/gen_rulings_1210.py).

fn run(args: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout)
            .unwrap()
            .trim_end()
            .to_string(),
        String::from_utf8(out.stderr)
            .unwrap()
            .trim_end()
            .to_string(),
    )
}

/// The answer of an expression that reads no file, and what it tells.
fn answer(query: &str) -> String {
    let (success, out, err) = run(&[query]);
    assert!(success, "{query}: {err}");
    match err.is_empty() {
        true => out,
        false => format!("{out}\n{err}"),
    }
}

/// The refusal a query answers.
fn refusal(query: &str) -> String {
    let (success, _, err) = run(&[query]);
    assert!(!success, "{query} was taken");
    err
}

/// A query on a file of `content`, written for the run in a
/// directory of this test's and removed after it: whether it was
/// answered, its answer and what it told. The file is named by the
/// mount string's last part (`yaml2:plain.yaml` reads `plain.yaml`).
fn on(query: &str, mount: &str, content: &str) -> (bool, String, String) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("quarb-rulings-1210-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let name = mount.rsplit(':').next().unwrap();
    let path = dir.join(name);
    std::fs::write(&path, content).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(&dir)
        .args([query, mount])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir(&dir);
    (
        out.status.success(),
        String::from_utf8(out.stdout)
            .unwrap()
            .trim_end()
            .to_string(),
        String::from_utf8(out.stderr)
            .unwrap()
            .trim_end()
            .to_string(),
    )
}

/// The answer of a query on a file, with what it tells.
fn answer_on(query: &str, mount: &str, content: &str) -> String {
    let (success, out, err) = on(query, mount, content);
    assert!(success, "{query} on {mount}: {err}");
    match err.is_empty() {
        true => out,
        false => format!("{out}\n{err}"),
    }
}

/// The refusal of a query on a file.
fn refusal_on(query: &str, mount: &str, content: &str) -> String {
    let (success, _, err) = on(query, mount, content);
    assert!(!success, "{query} on {mount} was taken");
    err
}

/// AS244: each answers null, tells nothing, and the run goes on; each refused the null by its kind, or answered an empty thing of its own (`dim` the size of a list of one, `xml` an empty item).
#[test]
fn a_null_topic_is_the_missing_table_or_record() {
    assert_eq!(answer(r#"= null | keys"#), r#"null"#);
    assert_eq!(answer(r#"= null | values"#), r#"null"#);
    assert_eq!(answer(r#"= null | fields"#), r#"null"#);
    assert_eq!(answer(r#"= null | %"#), r#"null"#);
    assert_eq!(answer(r#"= null | columns"#), r#"null"#);
    assert_eq!(answer(r#"= null | transpose"#), r#"null"#);
    assert_eq!(answer(r#"= null | pivot(:a; :b; :c)"#), r#"null"#);
    assert_eq!(answer(r#"= null | melt"#), r#"null"#);
    assert_eq!(answer(r#"= null | stack"#), r#"null"#);
    assert_eq!(answer(r#"= null | unstack"#), r#"null"#);
    assert_eq!(answer(r#"= null | autoindex"#), r#"null"#);
    assert_eq!(answer(r#"= null | autocast"#), r#"null"#);
    assert_eq!(answer(r#"= null | correlate(:a)"#), r#"null"#);
    assert_eq!(answer(r#"= null | csv"#), r#"null"#);
    assert_eq!(answer(r#"= null | tree"#), r#"null"#);
    assert_eq!(answer(r#"= null | cell(1; 1)"#), r#"null"#);
    assert_eq!(answer(r#"= null | rename(x = :a)"#), r#"null"#);
    assert_eq!(answer(r#"= null | explode(:@m)"#), r#"null"#);
    assert_eq!(answer(r#"= null | dim"#), r#"null"#);
    assert_eq!(answer(r#"= null | xml"#), r#"null"#);
    assert_eq!(answer(r#"= null | html"#), r#"null"#);
    assert_eq!(answer(r#"= null | markdown"#), r#"null"#);
    assert_eq!(answer(r#"= null | row-to-header"#), r#"null"#);
    assert_eq!(answer(r#"= null | header-to-row"#), r#"null"#);
    assert_eq!(answer(r#"= null | atrep"#), r#"null"#);
    assert_eq!(answer(r#"= null | conllu"#), r#"null"#);
}

/// The null passes in its place and the command runs on the others: after the plain pipe, under the map pipe and in the call form.
#[test]
fn the_threads_beside_a_null_answer_their_own() {
    assert_eq!(
        answer(
            r#"= @(%(t = "Iliad"; m = %(lang = "grc"; books = 24)); %(t = "Emma"; m = null)) $| (:m | keys)"#
        ),
        r#"@(@("lang"; "books"); null)"#
    );
    assert_eq!(
        answer(r#"= @(%(a = 1); null) $| keys"#),
        r#"@(@("a"); null)"#
    );
    assert_eq!(
        answer(r#"= @(%(a = 1); null; %(b = 2)) $| values"#),
        r#"@(@(1); null; @(2))"#
    );
    assert_eq!(answer(r#"= keys(null)"#), r#"null"#);
    assert_eq!(
        answer(r#"= %(k = keys(null); n = dim(null))"#),
        r#"%(k = null; n = null)"#
    );
    assert_eq!(answer(r#"= null | transpose | count"#), r#"null"#);
    assert_eq!(answer(r#"= null | keys | first"#), r#"null"#);
    assert_eq!(
        answer(r#"= @(#(@(t; n); %("a"; 1); %("b"; 2)); null) $| dim"#),
        r#"@(@(2; 2); null)"#
    );
    assert_eq!(
        answer_on(
            r#"/row | ::payload | decode(json) | keys"#,
            r#"payload.csv"#,
            r#"id,payload
1,"{""a"": 1, ""b"": 2}"
2,
3,"{""c"": 3}"
"#
        ),
        r#"@("a"; "b")
null
@("c")"#
    );
    assert_eq!(
        answer_on(
            r#"/row | ::payload | decode(json) | values"#,
            r#"payload.csv"#,
            r#"id,payload
1,"{""a"": 1, ""b"": 2}"
2,
3,"{""c"": 3}"
"#
        ),
        r#"@(1; 2)
null
@(3)"#
    );
}

/// The threads beside a null stay the threads they are of their context: each keeps its number, and the context the command reads holds the nulls too (spec: "`$THREAD` is the thread's ordinal in the current context, counted from one", and of `$NTHREADS`, "the number of threads in the context"). The command was run on them as a context of their own, numbered from one (the review of 2026-12-17, commands B1): `first($THREAD)` took one item of the second thread where a null stood first.
#[test]
fn the_threads_beside_a_null_keep_their_numbers() {
    let lists = "@(null; @(10; 20; 30); @(40; 50; 60))";
    for (command, answer_of) in [
        ("first($THREAD)", "null\n@(10; 20)\n@(40; 50; 60)"),
        ("first($NTHREADS)", "null\n@(10; 20; 30)\n@(40; 50; 60)"),
        ("first(@_ | count)", "null\n@(10; 20; 30)\n@(40; 50; 60)"),
        ("percentile($THREAD * 25)", "null\n20\n55.0"),
        ("top($THREAD; $_)", "null\n@(30; 20)\n@(60; 50; 40)"),
        ("sample($THREAD; --seed=7) | count", "null\n2\n3"),
    ] {
        assert_eq!(
            answer(&format!("= {lists} | ... | {command}")),
            answer_of,
            "{command}"
        );
    }
    // a null between two, and at the end
    assert_eq!(
        answer("= @(null; @(10; 20; 30); null; @(40; 50; 60); null) | ... | first($THREAD - 1)"),
        "null\n@(10)\nnull\n@(40; 50; 60)\nnull"
    );
    // a table's or a record's command (AS244)
    assert_eq!(
        answer("= @(null; %(a = 1; b = 2); %(c = 3; d = 4; e = 5)) | ... | keys | first($THREAD)"),
        "null\n@(\"a\"; \"b\")\n@(\"c\"; \"d\"; \"e\")"
    );
    // an item's ordinal under the map pipe, one level down too
    assert_eq!(
        answer(&format!("= {lists} $| first($ord)")),
        "@(null; @(10; 20); @(40; 50; 60))"
    );
    assert_eq!(
        answer("= @(@(@(1; 2; 3); null; @(4; 5; 6)); @(null; @(7; 8; 9))) $| ($_ $| first($ord))"),
        "@(@(@(1); null; @(4; 5; 6)); @(null; @(7; 8)))"
    );
    // with no null the numbers are the same ones
    assert_eq!(
        answer("= @(@(10; 20; 30); @(1; 2; 3); @(40; 50; 60)) | ... | first($THREAD)"),
        "@(10)\n@(1; 2)\n@(40; 50; 60)"
    );
    // and the same command in a field, which was right
    assert_eq!(
        answer(&format!(
            "= {lists} | ... | %(t = $THREAD; f = first($THREAD))"
        )),
        "%(t = 1; f = null)\n%(t = 2; f = @(10; 20))\n%(t = 3; f = @(40; 50; 60))"
    );
}

/// What the ruling leaves as it was.
#[test]
fn another_kind_is_refused_by_kind_and_the_aggregation_pipe_is_untouched() {
    assert_eq!(
        refusal(r#"= 5 | keys"#),
        r#"error REFUSED (query): refused: keys: keys reads a record's field names or a table's header, not a number"#
    );
    assert_eq!(
        refusal(r#"= "x" | keys"#),
        r#"error REFUSED (query): refused: keys: keys reads a record's field names or a table's header, not text"#
    );
    assert_eq!(
        refusal(r#"= @(1; 2) | transpose"#),
        r#"error REFUSED (query): refused: transpose: row 1 is a number and no list; transpose takes a table or a list of lists"#
    );
    assert_eq!(
        refusal(r#"= 5 | pivot(:a; :b; :c)"#),
        r#"error REFUSED (query): refused: pivot: value 1 is a number, not a record"#
    );
    assert_eq!(answer(r#"= %(a = 1) | keys"#), r#"@("a")"#);
    assert_eq!(answer(r#"= null @| count"#), r#"1"#);
    assert_eq!(
        refusal(r#"= null @| keys"#),
        r#"error REFUSED (query): refused: keys: keys reads a list of records, one list of names per record; this list is not all records"#
    );
    assert_eq!(answer(r#"= null | %(a = 1)"#), r#"%(a = 1)"#);
    assert_eq!(answer(r#"= null | json"#), r#"null"#);
    assert_eq!(answer(r#"= null | type"#), r#"null"#);
    assert_eq!(
        answer(r#"= null | kaiv"#),
        r#".!kaiv

[/@results]
!null
value=
[]"#
    );
    assert_eq!(
        answer(r#"= #(@(t; n); %("a"; 1); %("b"; 2)) | dim"#),
        r#"@(2; 2)"#
    );
}

/// AS245: one refusal on every route, naming the key, the mapping's path and where the mapping begins: a file of plain keys (it kept the last), one with a tag of its own, a number as a key or a core tag beside them, one with a merge key (it lost the merge), the key inside a merged mapping, in a list's item, and in the first and the second document of a stream.
#[test]
fn a_yaml_key_written_twice_refuses_the_file() {
    assert_eq!(
        refusal_on(
            r#"^ | json"#,
            r#"plain.yaml"#,
            r#"shelf: epic
shelf: lyric
"#
        ),
        r#"error SOURCE_NOT_OPENED (mount): mount 'plain.yaml': parsing YAML: the key 'shelf' is written twice in the mapping at the root (it begins at line 1 column 1): a YAML mapping's keys are unique. Check the source: qua man SOURCE_NOT_OPENED"#
    );
    assert_eq!(
        refusal_on(
            r#"^ | json"#,
            r#"tagged.yaml"#,
            r#"scroll: !scroll Theogony
shelf: epic
shelf: lyric
"#
        ),
        r#"error SOURCE_NOT_OPENED (mount): mount 'tagged.yaml': parsing YAML: the key 'shelf' is written twice in the mapping at the root (it begins at line 1 column 1): a YAML mapping's keys are unique. Check the source: qua man SOURCE_NOT_OPENED"#
    );
    assert_eq!(
        refusal_on(
            r#"^ | json"#,
            r#"intkey.yaml"#,
            r#"1: one
shelf: epic
shelf: lyric
"#
        ),
        r#"error SOURCE_NOT_OPENED (mount): mount 'intkey.yaml': parsing YAML: the key 'shelf' is written twice in the mapping at the root (it begins at line 1 column 1): a YAML mapping's keys are unique. Check the source: qua man SOURCE_NOT_OPENED"#
    );
    assert_eq!(
        refusal_on(
            r#"^ | json"#,
            r#"coretag.yaml"#,
            r#"seal: !!binary oexa
shelf: epic
shelf: lyric
"#
        ),
        r#"error SOURCE_NOT_OPENED (mount): mount 'coretag.yaml': parsing YAML: the key 'shelf' is written twice in the mapping at the root (it begins at line 1 column 1): a YAML mapping's keys are unique. Check the source: qua man SOURCE_NOT_OPENED"#
    );
    assert_eq!(
        refusal_on(
            r#"^ | json"#,
            r#"merged.yaml"#,
            r#"base: &b
  room: east
epic:
  <<: *b
  scrolls: 2
shelf: epic
shelf: lyric
"#
        ),
        r#"error SOURCE_NOT_OPENED (mount): mount 'merged.yaml': parsing YAML: the key 'shelf' is written twice in the mapping at the root (it begins at line 1 column 1): a YAML mapping's keys are unique. Check the source: qua man SOURCE_NOT_OPENED"#
    );
    assert_eq!(
        refusal_on(
            r#"^ | json"#,
            r#"inside.yaml"#,
            r#"base: &b
  room: east
epic:
  <<: *b
  room: west
  room: north
"#
        ),
        r#"error SOURCE_NOT_OPENED (mount): mount 'inside.yaml': parsing YAML: the key 'room' is written twice in the mapping at /epic (it begins at line 4 column 3): a YAML mapping's keys are unique. Check the source: qua man SOURCE_NOT_OPENED"#
    );
    assert_eq!(
        refusal_on(
            r#"^ | json"#,
            r#"item.yaml"#,
            r#"shelves:
  - room: east
  - room: west
    room: north
"#
        ),
        r#"error SOURCE_NOT_OPENED (mount): mount 'item.yaml': parsing YAML: the key 'room' is written twice in the mapping at /shelves/2 (it begins at line 3 column 5): a YAML mapping's keys are unique. Check the source: qua man SOURCE_NOT_OPENED"#
    );
    assert_eq!(
        refusal_on(
            r#"^ | json"#,
            r#"first.yaml"#,
            r#"---
shelf: epic
shelf: lyric
---
shelf: a
"#
        ),
        r#"error SOURCE_NOT_OPENED (mount): mount 'first.yaml': parsing YAML: the key 'shelf' is written twice in the mapping at /1 (it begins at line 2 column 1): a YAML mapping's keys are unique. Check the source: qua man SOURCE_NOT_OPENED"#
    );
    assert_eq!(
        refusal_on(
            r#"^ | json"#,
            r#"second.yaml"#,
            r#"a: 1
---
shelf: epic
shelf: lyric
"#
        ),
        r#"error SOURCE_NOT_OPENED (mount): mount 'second.yaml': parsing YAML: the key 'shelf' is written twice in the mapping at /2 (it begins at line 3 column 1): a YAML mapping's keys are unique. Check the source: qua man SOURCE_NOT_OPENED"#
    );
    assert_eq!(
        refusal_on(
            r#"/shelf"#,
            r#"yaml2:plain.yaml"#,
            r#"shelf: epic
shelf: lyric
"#
        ),
        r#"error SOURCE_NOT_OPENED (mount): mount 'yaml2:plain.yaml': parsing YAML: the key 'shelf' is written twice in the mapping at the root (it begins at line 1 column 1): a YAML mapping's keys are unique. Check the source: qua man SOURCE_NOT_OPENED"#
    );
}

/// By the value the core schema gives each (YAML 1.2.2, 3.2.1.3): `0x1F` beside `31` is one key written twice, as two spellings of a float, of a truth value and of null are; a number twice, and a quoted text twice.
#[test]
fn keys_are_equal_as_yaml_has_them_equal() {
    assert_eq!(
        refusal_on(
            r#"^ | json"#,
            r#"hexdec.yaml"#,
            r#"0x1F: a
31: b
"#
        ),
        r#"error SOURCE_NOT_OPENED (mount): mount 'hexdec.yaml': parsing YAML: the keys '0x1F' and '31' of the mapping at the root (it begins at line 1 column 1) are one key in YAML, written twice: a YAML mapping's keys are unique. Check the source: qua man SOURCE_NOT_OPENED"#
    );
    assert_eq!(
        refusal_on(
            r#"^ | json"#,
            r#"floats.yaml"#,
            r#"1.0: a
1.00: b
"#
        ),
        r#"error SOURCE_NOT_OPENED (mount): mount 'floats.yaml': parsing YAML: the keys '1.0' and '1.00' of the mapping at the root (it begins at line 1 column 1) are one key in YAML, written twice: a YAML mapping's keys are unique. Check the source: qua man SOURCE_NOT_OPENED"#
    );
    assert_eq!(
        refusal_on(
            r#"^ | json"#,
            r#"bools.yaml"#,
            r#"true: a
True: b
"#
        ),
        r#"error SOURCE_NOT_OPENED (mount): mount 'bools.yaml': parsing YAML: the keys 'true' and 'True' of the mapping at the root (it begins at line 1 column 1) are one key in YAML, written twice: a YAML mapping's keys are unique. Check the source: qua man SOURCE_NOT_OPENED"#
    );
    assert_eq!(
        refusal_on(
            r#"^ | json"#,
            r#"nulls.yaml"#,
            r#"~: a
null: b
"#
        ),
        r#"error SOURCE_NOT_OPENED (mount): mount 'nulls.yaml': parsing YAML: the keys '~' and 'null' of the mapping at the root (it begins at line 1 column 1) are one key in YAML, written twice: a YAML mapping's keys are unique. Check the source: qua man SOURCE_NOT_OPENED"#
    );
    assert_eq!(
        refusal_on(
            r#"^ | json"#,
            r#"number.yaml"#,
            r#"31: a
31: b
"#
        ),
        r#"error SOURCE_NOT_OPENED (mount): mount 'number.yaml': parsing YAML: the key '31' is written twice in the mapping at the root (it begins at line 1 column 1): a YAML mapping's keys are unique. Check the source: qua man SOURCE_NOT_OPENED"#
    );
    assert_eq!(
        refusal_on(
            r#"^ | json"#,
            r#"quoted.yaml"#,
            r#""31": a
"31": b
"#
        ),
        r#"error SOURCE_NOT_OPENED (mount): mount 'quoted.yaml': parsing YAML: the key '31' is written twice in the mapping at the root (it begins at line 1 column 1): a YAML mapping's keys are unique. Check the source: qua man SOURCE_NOT_OPENED"#
    );
    assert_eq!(
        answer_on(
            r#"^ | json"#,
            r#"two-names.yaml"#,
            r#"0x1F: a
"31": b
"#
        ),
        r#"{"0x1F": "a", "31": "b"}"#
    );
}

/// AS247, settled at 09:20: a key's name is its text, and two keys of one mapping with one name refuse the file; here two keys in YAML, a text and the number, the boolean or null it spells (the text is lang's of 08:14).
#[test]
fn a_text_key_beside_the_same_plain_key_is_refused_in_its_own_words() {
    assert_eq!(
        refusal_on(
            r#"^ | json"#,
            r#"text-number.yaml"#,
            r#""31": a
31: b
"#
        ),
        r#"error SOURCE_NOT_OPENED (mount): mount 'text-number.yaml': parsing YAML: the keys "31" and 31 of the mapping at the root are two keys in YAML, a text and the number it spells, and one name here: the file is refused; rename one of the two. Check the source: qua man SOURCE_NOT_OPENED"#
    );
    assert_eq!(
        refusal_on(
            r#"^ | json"#,
            r#"text-boolean.yaml"#,
            r#""true": a
true: b
"#
        ),
        r#"error SOURCE_NOT_OPENED (mount): mount 'text-boolean.yaml': parsing YAML: the keys "true" and true of the mapping at the root are two keys in YAML, a text and the boolean it spells, and one name here: the file is refused; rename one of the two. Check the source: qua man SOURCE_NOT_OPENED"#
    );
    assert_eq!(
        refusal_on(
            r#"^ | json"#,
            r#"text-null.yaml"#,
            r#""null": a
null: b
"#
        ),
        r#"error SOURCE_NOT_OPENED (mount): mount 'text-null.yaml': parsing YAML: the keys "null" and null of the mapping at the root are two keys in YAML, a text and null, and one name here: the file is refused; rename one of the two. Check the source: qua man SOURCE_NOT_OPENED"#
    );
}

/// A tag of the file's own no longer renames the keys beside it (`0x1F` read `31`, `True` `true`, `~` `null`), and neither does a key that is a list (the review of 2026-12-17, values W3 and R3: that file kept the reading by type until 0.80).
#[test]
fn a_key_is_named_as_it_is_written_whatever_else_the_file_holds() {
    assert_eq!(
        answer_on(
            r#"^ | json"#,
            r#"keys.yaml"#,
            r#"0x1F: a
True: b
~: c
1.50: d
1e3: e
"#
        ),
        r#"{"0x1F": "a", "True": "b", "~": "c", "1.50": "d", "1e3": "e"}"#
    );
    assert_eq!(
        answer_on(
            r#"^ | json"#,
            r#"keys-tagged.yaml"#,
            r#"scroll: !scroll Theogony
0x1F: a
True: b
~: c
1.50: d
1e3: e
"#
        ),
        r#"{"scroll": "Theogony", "0x1F": "a", "True": "b", "~": "c", "1.50": "d", "1e3": "e"}"#
    );
    assert_eq!(
        answer_on(
            r#"/* | :name @| join(" | ")"#,
            r#"keys-tagged.yaml"#,
            r#"scroll: !scroll Theogony
0x1F: a
True: b
~: c
1.50: d
1e3: e
"#
        ),
        r#"scroll | 0x1F | True | ~ | 1.50 | 1e3"#
    );
    assert_eq!(
        answer_on(
            r#"^ | json"#,
            r#"keys-list.yaml"#,
            r#"[1, 2]: pair
0x1F: a
True: b
"#
        ),
        r#"{"- 1\n- 2": "pair", "0x1F": "a", "True": "b"}"#
    );
    assert_eq!(
        answer_on(
            r#"^ | json"#,
            r#"negative.yaml"#,
            r#"-283: cold
-48: cool
"#
        ),
        r#"{"-283": "cold", "-48": "cool"}"#
    );
    assert_eq!(
        answer_on(
            r#"/epic | %"#,
            r#"merge-tagged.yaml"#,
            r#"scroll: !scroll Theogony
base: &b
  room: east
epic:
  <<: *b
  scrolls: 2
"#
        ),
        r#"%(scrolls = 2; room = "east")"#
    );
}

/// A text that writes a key twice is no YAML there and answers null, as its other failures do (it kept the last value); and what a mount of the text reads, decode reads: a tag of the file's own, a stream as the list of its documents, a merge key applied (it answered null for the first two and kept `<<` as a key).
#[test]
fn decode_reads_through_the_same_reader() {
    assert_eq!(
        answer_on(
            r#"^ | ::twice | decode(yaml)"#,
            r#"texts.json"#,
            r#"{"twice": "shelf: epic\nshelf: lyric\n", "hexdec": "0x1F: a\n31: b", "plain": "shelf: epic\nroom: east", "tagged": "scroll: !scroll Theogony\n0x1F: a", "stream": "a: 1\n---\nb: 2", "merge": "base: &b {room: east}\nepic:\n  <<: *b\n  n: 1"}"#
        ),
        r#"null"#
    );
    assert_eq!(
        answer_on(
            r#"^ | ::hexdec | decode(yaml)"#,
            r#"texts.json"#,
            r#"{"twice": "shelf: epic\nshelf: lyric\n", "hexdec": "0x1F: a\n31: b", "plain": "shelf: epic\nroom: east", "tagged": "scroll: !scroll Theogony\n0x1F: a", "stream": "a: 1\n---\nb: 2", "merge": "base: &b {room: east}\nepic:\n  <<: *b\n  n: 1"}"#
        ),
        r#"null"#
    );
    assert_eq!(
        answer_on(
            r#"^ | ::plain | decode(yaml)"#,
            r#"texts.json"#,
            r#"{"twice": "shelf: epic\nshelf: lyric\n", "hexdec": "0x1F: a\n31: b", "plain": "shelf: epic\nroom: east", "tagged": "scroll: !scroll Theogony\n0x1F: a", "stream": "a: 1\n---\nb: 2", "merge": "base: &b {room: east}\nepic:\n  <<: *b\n  n: 1"}"#
        ),
        r#"%(shelf = "epic"; room = "east")"#
    );
    assert_eq!(
        answer_on(
            r#"^ | ::tagged | decode(yaml)"#,
            r#"texts.json"#,
            r#"{"twice": "shelf: epic\nshelf: lyric\n", "hexdec": "0x1F: a\n31: b", "plain": "shelf: epic\nroom: east", "tagged": "scroll: !scroll Theogony\n0x1F: a", "stream": "a: 1\n---\nb: 2", "merge": "base: &b {room: east}\nepic:\n  <<: *b\n  n: 1"}"#
        ),
        r#"%(scroll = "Theogony"; "0x1F" = "a")"#
    );
    assert_eq!(
        answer_on(
            r#"^ | ::stream | decode(yaml)"#,
            r#"texts.json"#,
            r#"{"twice": "shelf: epic\nshelf: lyric\n", "hexdec": "0x1F: a\n31: b", "plain": "shelf: epic\nroom: east", "tagged": "scroll: !scroll Theogony\n0x1F: a", "stream": "a: 1\n---\nb: 2", "merge": "base: &b {room: east}\nepic:\n  <<: *b\n  n: 1"}"#
        ),
        r#"@(%(a = 1); %(b = 2))"#
    );
    assert_eq!(
        answer_on(
            r#"^ | ::merge | decode(yaml)"#,
            r#"texts.json"#,
            r#"{"twice": "shelf: epic\nshelf: lyric\n", "hexdec": "0x1F: a\n31: b", "plain": "shelf: epic\nroom: east", "tagged": "scroll: !scroll Theogony\n0x1F: a", "stream": "a: 1\n---\nb: 2", "merge": "base: &b {room: east}\nepic:\n  <<: *b\n  n: 1"}"#
        ),
        r#"%(base = %(room = "east"); epic = %(n = 1; room = "east"))"#
    );
}

/// Keys are equal as values (spec: sec:record-scalar): a number written twice names one field twice and is refused as a text key is, where `1` beside the text "1" is two keys (the check held for a text key alone; lang's find of 2026-12-10).
#[test]
fn a_record_literal_names_a_number_key_once() {
    assert_eq!(
        refusal(r#"= %(1 = "a"; 1 = "b")"#),
        r#"error SYNTAX (query): parse error: record names the field 1 twice: a key names one field (at character 21)"#
    );
    assert_eq!(
        refusal(r#"= %(1.5 = 1; 1.5 = 2)"#),
        r#"error SYNTAX (query): parse error: record names the field 1.5 twice: a key names one field (at character 21)"#
    );
    assert_eq!(
        refusal(r#"= %(a = 1; a = 2)"#),
        r#"error SYNTAX (query): parse error: record names the field 'a' twice — name one explicitly: other-a = … (at character 17)"#
    );
    assert_eq!(
        answer(r#"= %(1 = "a"; "1" = "b")"#),
        r#"%(1 = "a"; "1" = "b")"#
    );
    assert_eq!(answer(r#"= %(1 = "a"; 2 = "b")"#), r#"%(1 = "a"; 2 = "b")"#);
}

/// AS246 as lang read it: the block is no YAML and no header, the text is read with none, and the warning names the key and its two values (the note was read so in silence, its declared title gone).
#[test]
fn a_yaml_header_that_writes_a_key_twice_is_told() {
    assert_eq!(
        answer_on(
            r#"^ | ::title"#,
            r#"text:note.md"#,
            r#"---
title: Iliad
title: Odyssey
author: Homer
---
Sing, goddess.
"#
        ),
        r#"null
warning YAML_HEADER_UNREAD (mount): the YAML header is not read: its key 'title' is written twice ("Iliad", "Odyssey"), and a YAML mapping's keys are unique; the text is read with no header"#
    );
    assert_eq!(
        answer_on(
            r#"^ | ::title"#,
            r#"text:whole.md"#,
            r#"---
title: Iliad
author: Homer
---
Sing, goddess.
"#
        ),
        r#"Iliad"#
    );
    assert_eq!(
        answer_on(
            r#"//h1 @| count"#,
            r#"note.md"#,
            r#"---
title: Iliad
title: Odyssey
author: Homer
---
Sing, goddess.
"#
        ),
        r#"0
warning YAML_HEADER_UNREAD (mount): the YAML header is not read: its key 'title' is written twice ("Iliad", "Odyssey"), and a YAML mapping's keys are unique; the text is read with no header"#
    );
    assert_eq!(
        answer_on(
            r#"^ | ::title"#,
            r#"text:long.md"#,
            r#"---
title: Sing, goddess, the anger of Peleus' son Achilles Sing, goddess, the anger of Peleus' son Achilles 
title: Odyssey
---
body
"#
        ),
        r#"null
warning YAML_HEADER_UNREAD (mount): the YAML header is not read: its key 'title' is written twice ("Sing, goddess, the anger of Peleus' s…", "Odyssey"), and a YAML mapping's keys are unique; the text is read with no header"#
    );
}

/// THE TABLE IS THE RULE: every built-in command that rides the plain
/// pipe and whose on-null cell in the inventory says null answers
/// null to a null topic, with nothing told. The calls are the ones
/// the generator's run took, the bare name where it parses and
/// operands where it wants them. A row the table gains must be given
/// a call here, or be named among the three left out with its
/// reason.
#[test]
fn every_cell_of_null_is_held() {
    // (name, the call it is run as)
    let calls: &[(&str, &str)] = &[
        (r#"graft"#, r#"graft"#),
        (r#"upper"#, r#"upper"#),
        (r#"lower"#, r#"lower"#),
        (r#"title"#, r#"title"#),
        (r#"trim"#, r#"trim"#),
        (r#"ltrim"#, r#"ltrim"#),
        (r#"rtrim"#, r#"rtrim"#),
        (r#"alpha"#, r#"alpha"#),
        (r#"digit"#, r#"digit"#),
        (r#"alnum"#, r#"alnum"#),
        (r#"cc"#, r#"cc"#),
        (r#"gc"#, r#"gc"#),
        (r#"bc"#, r#"bc"#),
        (r#"wc"#, r#"wc"#),
        (r#"lc"#, r#"lc"#),
        (r#"sc"#, r#"sc"#),
        (r#"chars"#, r#"chars"#),
        (r#"levenshtein"#, r#"levenshtein"#),
        (r#"jaro_winkler"#, r#"jaro_winkler"#),
        (r#"casefold"#, r#"casefold"#),
        (r#"deaccent"#, r#"deaccent"#),
        (r#"stem"#, r#"stem"#),
        (r#"s"#, r#"s"#),
        (r#"captures"#, r#"captures"#),
        (r#"substr"#, r#"substr"#),
        (r#"pad"#, r#"pad"#),
        (r#"lpad"#, r#"lpad"#),
        (r#"rpad"#, r#"rpad"#),
        (r#"repeat"#, r#"repeat"#),
        (r#"indent"#, r#"indent"#),
        (r#"round"#, r#"round"#),
        (r#"floor"#, r#"floor"#),
        (r#"ceil"#, r#"ceil"#),
        (r#"abs"#, r#"abs"#),
        (r#"neg"#, r#"neg"#),
        (r#"factorial"#, r#"factorial"#),
        (r#"choose"#, r#"choose"#),
        (r#"log"#, r#"log"#),
        (r#"log2"#, r#"log2"#),
        (r#"log10"#, r#"log10"#),
        (r#"exp"#, r#"exp"#),
        (r#"sqrt"#, r#"sqrt"#),
        (r#"pow"#, r#"pow"#),
        (r#"loglik"#, r#"loglik"#),
        (r#"chi2"#, r#"chi2"#),
        (r#"mi"#, r#"mi"#),
        (r#"t_score"#, r#"t_score"#),
        (r#"log_dice"#, r#"log_dice"#),
        (r#"dice"#, r#"dice"#),
        (r#"haversine"#, r#"haversine"#),
        (r#"nfc"#, r#"nfc"#),
        (r#"nfd"#, r#"nfd"#),
        (r#"vowels"#, r#"vowels"#),
        (r#"stress"#, r#"stress"#),
        (r#"stress_at"#, r#"stress_at"#),
        (r#"unstress"#, r#"unstress"#),
        (r#"accent"#, r#"accent"#),
        (r#"translit"#, r#"translit"#),
        (r#"modernize"#, r#"modernize"#),
        (r#"sha256"#, r#"sha256"#),
        (r#"base64"#, r#"base64"#),
        (r#"base64url"#, r#"base64url"#),
        (r#"base32"#, r#"base32"#),
        (r#"crockford32"#, r#"crockford32"#),
        (r#"hex"#, r#"hex"#),
        (r#"decode"#, r#"decode(base64)"#),
        (r#"quantity"#, r#"quantity"#),
        (r#"convert"#, r#"convert"#),
        (r#"unit"#, r#"unit"#),
        (r#"magnitude"#, r#"magnitude"#),
        (r#"scale"#, r#"scale"#),
        (r#"dfmt"#, r#"dfmt"#),
        (r#"dimension"#, r#"dimension"#),
        (r#"@"#, r#"@"#),
        (r#"%"#, r#"%"#),
        (r#"rows"#, r#"rows"#),
        (r#"columns"#, r#"columns"#),
        (r#"clean"#, r#"clean"#),
        (r#"slug"#, r#"slug"#),
        (r#"correlate"#, r#"correlate(:a)"#),
        (r#"header"#, r#"header"#),
        (r#"dim"#, r#"dim"#),
        (r#"keys"#, r#"keys"#),
        (r#"fields"#, r#"fields"#),
        (r#"nulls"#, r#"nulls"#),
        (r#"map"#, r#"map(round)"#),
        (r#"values"#, r#"values"#),
        (r#"cell"#, r#"cell(1; 1)"#),
        (r#"row-to-header"#, r#"row-to-header"#),
        (r#"header-to-row"#, r#"header-to-row"#),
        (r#"rename"#, r#"rename(x = :a)"#),
        (r#"explode"#, r#"explode(:@m)"#),
        (r#"describe"#, r#"describe"#),
        (r#"transpose"#, r#"transpose"#),
        (r#"stack"#, r#"stack"#),
        (r#"unstack"#, r#"unstack"#),
        (r#"autoindex"#, r#"autoindex"#),
        (r#"autocast"#, r#"autocast"#),
        (r#"pivot"#, r#"pivot(:a; :b; :c)"#),
        (r#"datetime"#, r#"datetime"#),
        (r#"epoch"#, r#"epoch"#),
        (r#"truncate"#, r#"truncate"#),
        (r#"isoformat"#, r#"isoformat"#),
        (r#"offset"#, r#"offset"#),
        (r#"year"#, r#"year"#),
        (r#"month"#, r#"month"#),
        (r#"day"#, r#"day"#),
        (r#"hour"#, r#"hour"#),
        (r#"minute"#, r#"minute"#),
        (r#"second"#, r#"second"#),
        (r#"weekday"#, r#"weekday"#),
        (r#"date"#, r#"date"#),
        (r#"isodate"#, r#"isodate"#),
        (r#"isomonth"#, r#"isomonth"#),
        (r#"isoweek"#, r#"isoweek"#),
        (r#"seconds"#, r#"seconds"#),
        (r#"minutes"#, r#"minutes"#),
        (r#"hours"#, r#"hours"#),
        (r#"days"#, r#"days"#),
        (r#"duration"#, r#"duration"#),
        (r#"strftime"#, r#"strftime"#),
        (r#"strptime"#, r#"strptime"#),
        (r#"calendar"#, r#"calendar"#),
        (r#"era"#, r#"era"#),
        (r#"period"#, r#"period"#),
        (r#"grain"#, r#"grain"#),
        (r#"time_anchor"#, r#"time_anchor"#),
        (r#"number"#, r#"number"#),
        (r#"nfmt"#, r#"nfmt"#),
        (r#"file"#, r#"file"#),
        (r#"rank"#, r#"rank"#),
        (r#"sort_by"#, r#"sort_by(:a)"#),
        (r#"unique_by"#, r#"unique_by(:a)"#),
        (r#"min_by"#, r#"min_by(:a)"#),
        (r#"max_by"#, r#"max_by(:a)"#),
        (r#"top"#, r#"top(:a; :b)"#),
        (r#"bottom"#, r#"bottom(:a; :b)"#),
        (r#"count"#, r#"count"#),
        (r#"any"#, r#"any"#),
        (r#"all"#, r#"all"#),
        (r#"sum"#, r#"sum"#),
        (r#"prod"#, r#"prod"#),
        (r#"min"#, r#"min"#),
        (r#"max"#, r#"max"#),
        (r#"mean"#, r#"mean"#),
        (r#"median"#, r#"median"#),
        (r#"percentile"#, r#"percentile"#),
        (r#"std"#, r#"std"#),
        (r#"var"#, r#"var"#),
        (r#"entropy"#, r#"entropy"#),
        (r#"yule_k"#, r#"yule_k"#),
        (r#"mtld"#, r#"mtld"#),
        (r#"ttr"#, r#"ttr"#),
        (r#"hapax"#, r#"hapax"#),
        (r#"sort"#, r#"sort"#),
        (r#"unique"#, r#"unique"#),
        (r#"reverse"#, r#"reverse"#),
        (r#"sample"#, r#"sample"#),
        (r#"shuffle"#, r#"shuffle"#),
        (r#"first"#, r#"first"#),
        (r#"last"#, r#"last"#),
        (r#"join"#, r#"join"#),
        (r#"frequencies"#, r#"frequencies"#),
        (r#"combinations"#, r#"combinations"#),
        (r#"pairs"#, r#"pairs"#),
        (r#"triples"#, r#"triples"#),
        (r#"permutations"#, r#"permutations"#),
        (r#"bigrams"#, r#"bigrams"#),
        (r#"trigrams"#, r#"trigrams"#),
        (r#"skipgrams"#, r#"skipgrams"#),
        (r#"jaccard"#, r#"jaccard"#),
        (r#"corr"#, r#"corr(:a; :b)"#),
        (r#"spearman"#, r#"spearman(:a; :b)"#),
        (r#"cosine"#, r#"cosine(:a; :b)"#),
        (r#"delta"#, r#"delta(:a; :b)"#),
        (r#"dp"#, r#"dp(:a; :b)"#),
        (r#"kappa"#, r#"kappa(:a; :b)"#),
        (r#"precision"#, r#"precision(:a; :b)"#),
        (r#"recall"#, r#"recall(:a; :b)"#),
        (r#"f1"#, r#"f1(:a; :b)"#),
        (r#"csv"#, r#"csv"#),
        (r#"xml"#, r#"xml"#),
        (r#"markdown"#, r#"markdown"#),
        (r#"html"#, r#"html"#),
        (r#"atrep"#, r#"atrep"#),
        (r#"conllu"#, r#"conllu"#),
        (r#"link"#, r#"link"#),
        (r#"bibref"#, r#"bibref"#),
        (r#"melt"#, r#"melt"#),
        (r#"tree"#, r#"tree"#),
    ];
    // `copy` writes the clipboard, and is in the first test's kin by
    // the dispatcher's list; `[]` is the predicate's brackets and no
    // word; `exchange` refuses a rate that is no quantity before it
    // looks at its topic.
    let left_out = ["copy", "[]", "exchange"];
    let table = include_str!("../../quarb/src/syntax/commands.tsv");
    let mut rows = table
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| l.split('\t').collect::<Vec<_>>());
    let head = rows.next().unwrap();
    let col = |name: &str| head.iter().position(|h| *h == name).unwrap();
    let (library, pipes, onnull) = (col("library"), col("pipes"), col("onnull"));
    let mut held = 0;
    for row in rows {
        let plain = row[pipes].split(' ').any(|p| p == "|");
        if !row[library].is_empty() || !plain || row[onnull] != "null" {
            continue;
        }
        let name = row[0];
        if left_out.contains(&name) {
            continue;
        }
        let Some((_, call)) = calls.iter().find(|(n, _)| *n == name) else {
            panic!("the command '{name}' has a cell of null and no call here");
        };
        let (success, out, err) = run(&[&format!("= null | {call}")]);
        assert!(
            success && out == "null" && err.is_empty(),
            "{call}: {out} {err}"
        );
        held += 1;
    }
    assert!(held >= 180, "{held} cells of null were held");
}
