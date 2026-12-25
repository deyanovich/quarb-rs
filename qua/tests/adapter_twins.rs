//! YAML, TOML and CBOR are read on the JSON mapping, so a query over
//! a JSON file has one answer over the same data in each of them.
//! This holds the three readers to that on the documents' own
//! transcripts: every query of the pages that mounts a JSON file of
//! its fixtures is run on the JSON file and on its twin in each
//! format, and the twin's answer has to be the JSON file's, the
//! twin's own file name folded back.
//!
//! The cases and the twins are lang's (its twin gate,
//! `adapters/twin-gate.py --export`, on 2026-12-10; the twins were
//! written by PyYAML, tomli-w and cbor2, so each reader is held
//! against a writer that is not ours). `tests/twins/cases.jsonl` has
//! one line a transcript with the formats this test holds it in:
//! what lang's gate holds by a rule of its own (CBOR's `map` for
//! JSON's `object`, a TOML twin written without its nulls) stays
//! with that gate. The generator is
//! logs/wip-0790/new-tests/gen_twins.py.
//!
//! One answer is each format's own and is no twin's: `:::type` of a
//! container, `object` and `array` in JSON, `mapping` and `sequence`
//! in YAML, `table` and `array` in TOML (the user's ruling of
//! 2026-12-22). The two transcripts that read it, `/teams/1:::type`
//! and `/teams/*/members/*[:::type = "object"] @| count` of
//! reference/adapter-metadata.tex, were held for YAML and TOML and
//! have left the table; the words are held in container_types.rs.
//!
//! Before 0.79 the CBOR reader answered null for a list-valued
//! property and resolved no `$ref`, and 87 of these differed.

use std::path::{Path, PathBuf};

fn twins() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/twins")
}

/// How a run ended, what it printed and what it said.
fn qua(dir: &Path, argv: &[String]) -> (Option<i32>, Vec<u8>, Vec<u8>) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env_clear()
        .env("QUARB_LOCALE", "C")
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", "/nonexistent")
        .current_dir(dir)
        .args(argv)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (out.status.code(), out.stdout, out.stderr)
}

/// Every occurrence of `from` in `bytes` as `to`.
fn folded(bytes: Vec<u8>, from: &str, to: &str) -> Vec<u8> {
    match String::from_utf8(bytes) {
        Ok(text) => text.replace(from, to).into_bytes(),
        Err(e) => e.into_bytes(),
    }
}

struct Case {
    page: String,
    fixtures: String,
    argv: Vec<String>,
    /// The operands that mount a JSON file, by place, with the file.
    mounts: Vec<(usize, String)>,
    formats: Vec<String>,
}

fn cases() -> Vec<Case> {
    let text = std::fs::read_to_string(twins().join("cases.jsonl")).unwrap();
    text.lines()
        .map(|line| {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            let texts = |key: &str| -> Vec<String> {
                v[key]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|x| x.as_str().unwrap().to_string())
                    .collect()
            };
            Case {
                page: v["page"].as_str().unwrap().to_string(),
                fixtures: v["fixtures"].as_str().unwrap().to_string(),
                argv: texts("argv"),
                mounts: v["mounts"]
                    .as_object()
                    .unwrap()
                    .iter()
                    .map(|(i, name)| (i.parse().unwrap(), name.as_str().unwrap().to_string()))
                    .collect(),
                formats: texts("formats"),
            }
        })
        .collect()
}

/// What differs for one transcript: a line for each format whose
/// twin does not answer what the JSON file answers.
fn differing(case: &Case) -> Vec<String> {
    let dir = twins().join(&case.fixtures);
    let want = qua(&dir, &case.argv);
    let mut out = Vec::new();
    for format in &case.formats {
        let mut argv = case.argv.clone();
        let mut names = Vec::new();
        for (i, name) in &case.mounts {
            let twin = format!("{}.{format}", name.strip_suffix(".json").unwrap());
            let head = argv[*i].strip_suffix(name.as_str()).unwrap().to_string();
            argv[*i] = format!("{head}{twin}");
            names.push((twin, name.clone()));
        }
        let (code, mut stdout, mut stderr) = qua(&dir, &argv);
        for (twin, name) in &names {
            stdout = folded(stdout, twin, name);
            stderr = folded(stderr, twin, name);
        }
        if (code, &stdout, &stderr) != (want.0, &want.1, &want.2) {
            out.push(format!(
                "{} ({format}): {:?}\n   json: {}\n   twin: {}",
                case.page,
                case.argv,
                String::from_utf8_lossy(&want.1).trim_end(),
                String::from_utf8_lossy(&stdout).trim_end()
            ));
        }
    }
    out
}

#[test]
fn a_twin_answers_what_its_json_file_answers() {
    let cases = cases();
    // (the table is not empty, and each format is held on most of it)
    for format in ["yaml", "toml", "cbor"] {
        let held = cases
            .iter()
            .filter(|c| c.formats.iter().any(|f| f == format))
            .count();
        assert!(held > 800, "{format}: {held} transcripts");
    }
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let share = cases.len().div_ceil(workers);
    let differing: Vec<String> = std::thread::scope(|scope| {
        let handles: Vec<_> = cases
            .chunks(share)
            .map(|part| scope.spawn(move || part.iter().flat_map(differing).collect::<Vec<_>>()))
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect()
    });
    assert!(
        differing.is_empty(),
        "{} of the twins differ:\n{}",
        differing.len(),
        differing.join("\n")
    );
}

/// A list's items are its children and no properties of the list,
/// under CBOR as under JSON: a list of scalars answered its items
/// under their ordinals, `tags::1`, and listed them in `:props` and
/// in its record, `%("1" = "tragedy"; "2" = "verse")`, where the JSON
/// reader answers null and `%()`. So the list's node digest parted,
/// and every subtree digest above it, the root's among them, between
/// a JSON file and its CBOR twin (lang's finding of 2026-12-23 from
/// its twin gate; as old as 0.79.0). The CBOR bytes are written here
/// by hand: a map of one key, a list of one map, texts.
#[test]
fn a_cbor_lists_items_are_no_properties_of_the_list() {
    let dir = std::env::temp_dir().join(format!("quarb-twins-list-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("nn.json"),
        r#"{"books": [{"title": "Hamlet", "tags": ["tragedy", "verse"]}]}"#,
    )
    .unwrap();
    let text = |s: &str| {
        let mut b = vec![0x60 + s.len() as u8];
        b.extend(s.as_bytes());
        b
    };
    let mut cbor = vec![0xA1];
    cbor.extend(text("books"));
    cbor.extend([0x81, 0xA2]);
    cbor.extend(text("title"));
    cbor.extend(text("Hamlet"));
    cbor.extend(text("tags"));
    cbor.push(0x82);
    cbor.extend(text("tragedy"));
    cbor.extend(text("verse"));
    std::fs::write(dir.join("nn.cbor"), cbor).unwrap();
    let answer = |query: &str, file: &str| {
        let (code, out, _) = qua(&dir, &[query.to_string(), file.to_string()]);
        assert_eq!(code, Some(0), "{query} {file}");
        String::from_utf8(out).unwrap().trim_end().to_string()
    };
    for (query, said) in [
        ("/books/1/tags | %", "%()"),
        ("/books/1/tags | :props", "@()"),
        ("/books/1/tags::1", "null"),
        ("/books/1/tags/1::", "tragedy"),
        ("/books/1::tags", "@(\"tragedy\"; \"verse\")"),
        (
            "/books/1 | %",
            "%(title = \"Hamlet\"; tags = @(\"tragedy\"; \"verse\"))",
        ),
    ] {
        assert_eq!(answer(query, "nn.json"), said, "{query}, JSON");
        assert_eq!(answer(query, "nn.cbor"), said, "{query}, CBOR");
    }
    // the digests of the two agree, node by node and at the root
    for query in ["//* | :node-digest", "^:subtree-digest"] {
        let json = answer(query, "nn.json");
        assert!(
            json.lines()
                .all(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit())),
            "{json}"
        );
        assert_eq!(answer(query, "nn.cbor"), json, "{query}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
