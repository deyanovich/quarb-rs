//! Documents declared in a model file and the notation of standard
//! input (spec: The Corpus Reading; the qua chapter).
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-declared-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn qua(dir: &Path, args: &[&str], input: &str) -> (String, String, bool) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_qua"))
        .current_dir(dir)
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

fn ok(dir: &Path, args: &[&str], input: &str) -> String {
    let (out, err, ok) = qua(dir, args, input);
    assert!(ok, "{args:?}: {err}");
    out
}

/// A node constructor whose role wears the trait `document` declares
/// a corpus: `text` is the body, every other key a declaration.
#[test]
fn a_model_document_container_is_a_corpus() {
    let dir = fixture("model");
    std::fs::write(
        dir.join("posts.json"),
        r#"{"posts": [
          {"id": 1, "title": "Ithaca", "author": "Homer", "posted": "1899-05-06",
           "body": "Tell me, Muse, of the man of many ways. He wandered far."},
          {"id": 2, "title": "Troy", "author": "Homer", "posted": "1899-05-07",
           "body": "Sing, goddess, the anger of Achilles."}]}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("blog.model"),
        "node /blog/post<document>: /posts/* | %(text = ::body; title = ::title; author = ::author; date = ::posted);\n",
    )
    .unwrap();
    let q = |query: &str| ok(&dir, &["--model", "blog.model", query, "posts.json"], "");
    assert_eq!(q("/blog/post::head:title"), "Ithaca\nTroy");
    assert_eq!(
        q("/blog/post[::head:title = \"Troy\"]::head:author"),
        "Homer"
    );
    assert_eq!(q("/blog/post//sentence @| count"), "3");
    assert_eq!(
        q("/blog/post[::head:title = \"Troy\"]//token @| count"),
        "9"
    );
    assert_eq!(q("/blog/post<document> @| count"), "2");
}

/// Standard input is read as JSON by default and never sniffed; a
/// notation flag names anything else.
#[test]
fn stdin_is_json_unless_a_flag_says() {
    let dir = fixture("stdin");
    assert_eq!(ok(&dir, &["/a::"], r#"{"a": 1}"#), "1");
    // JSON Lines are named: the default takes one JSON text
    let (_, err, good) = qua(&dir, &["/a::"], "{\"a\": 1}\n{\"a\": 2}\n");
    assert!(!good && err.contains("default notation"), "{err}");
    assert_eq!(
        ok(
            &dir,
            &["--format", "jsonl", "/*/a::"],
            "{\"a\": 1}\n{\"a\": 2}\n"
        ),
        "1\n2"
    );
    // markup is not guessed from a bracket
    let (_, err, good) = qua(&dir, &["/root/x::"], "<root><x>1</x></root>");
    assert!(!good && err.contains("JSON"), "{err}");
    assert_eq!(
        ok(&dir, &["--xml", "/root/x::"], "<root><x>1</x></root>"),
        "1"
    );
    assert_eq!(
        ok(
            &dir,
            &["--format", "xml", "/root/x::"],
            "<root><x>1</x></root>"
        ),
        "1"
    );
    assert_eq!(ok(&dir, &["--yaml", "/a::"], "a: 1\n"), "1");
    assert_eq!(ok(&dir, &["--toml", "/a::"], "a = 1\n"), "1");
    assert_eq!(
        ok(
            &dir,
            &["--html", "//p::"],
            "<html><body><p>hi</p></body></html>"
        ),
        "hi"
    );
    assert_eq!(
        ok(&dir, &["--text", "//paragraph @| count"], "One.\n\nTwo.\n"),
        "2"
    );
    assert_eq!(
        ok(&dir, &["--markdown", "//h1::"], "# Title\n\ntext\n"),
        "Title"
    );
    assert_eq!(ok(&dir, &["--format", "csv", "/*::a"], "a,b\n1,2\n"), "1");
    assert_eq!(ok(&dir, &["--format", "yml", "/a::"], "a: 1\n"), "1");
    let (_, err, good) = qua(&dir, &["--format", "jsonx", "/a::"], "{}");
    assert!(!good && err.contains("no such notation"), "{err}");
    let (_, err, good) = qua(&dir, &["--yaml", "--xml", "/a::"], "a: 1");
    assert!(!good, "{err}");
}

/// A text's walk is the same whether its sentences are computed or
/// one of them is declared (Readings, The Corpus Reading: `:::n` is
/// "counted through the document in reading order"). The sentence of
/// an item's own text stands before the blocks the item holds, as
/// the text reads. Once a sentence of the text was declared the
/// tier is stored, and there the item's sentence stood after its
/// blocks: a gloss came after its definition in `//sentence` and
/// `//token`, where `:::n` counted it first. (The review of
/// 2026-12-17, text W5.)
#[test]
fn a_declared_sentence_does_not_reorder_the_walk() {
    let dir = fixture("sentence-order");
    let tei = |first: &str| {
        format!(
            "<TEI xmlns=\"http://www.tei-c.org/ns/1.0\">\n<text><body>\n<list type=\"gloss\">\n\
             <label>ὅρος</label><item><p>{first}</p></item>\n\
             <label>ἄλλος</label><item><p>θεὸς ἦν.</p></item>\n\
             </list>\n</body></text></TEI>\n"
        )
    };
    std::fs::write(dir.join("computed.xml"), tei("λόγος ἐν ἀρχῇ.")).unwrap();
    std::fs::write(
        dir.join("declared.xml"),
        tei("<s xml:id=\"s1\"><w lemma=\"λόγος\">λόγος</w> ἐν ἀρχῇ.</s>"),
    )
    .unwrap();
    for file in ["corpus:computed.xml", "corpus:declared.xml"] {
        assert_eq!(
            ok(&dir, &["//sentence | %(t = ::; :::n)", file], "").replace('\n', " "),
            "%(t = \"ὅρος\"; n = 1) %(t = \"λόγος ἐν ἀρχῇ.\"; n = 2) \
             %(t = \"ἄλλος\"; n = 3) %(t = \"θεὸς ἦν.\"; n = 4)",
            "{file}"
        );
        assert_eq!(
            ok(&dir, &["//token::", file], "").replace('\n', " "),
            "ὅρος λόγος ἐν ἀρχῇ . ἄλλος θεὸς ἦν .",
            "{file}"
        );
        assert_eq!(
            ok(&dir, &["//unordered-item[1]/* | :name", file], "").replace('\n', " "),
            "sentence paragraph",
            "{file}"
        );
    }
}
