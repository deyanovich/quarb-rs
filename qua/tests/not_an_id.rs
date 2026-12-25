//! A node-id anchor over a value that can be no id is told (spec:
//! the node-id anchor; the user's ruling of 2026-11-28, relayed by
//! lang, of the eighth item of his sitting: "Agreed, warning,
//! NOT_AN_ID"). `((!x))`, a doubled group around a negation, is the
//! anchor's spelling: it read the boolean, stood on no node, and the
//! condition held for no row, exit 0 and no word said. The answer
//! stays what it was; the anchor is told once, with the count, the
//! first such value and, for a boolean, the negation's spelling.

use std::path::PathBuf;

/// A shelf of three books, the first of them lent. Their ids are 2,
/// 5 and 8.
fn shelf(tag: &str) -> (PathBuf, String) {
    let dir = std::env::temp_dir().join(format!("quarb-not-an-id-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("shelf.json");
    std::fs::write(
        &file,
        r#"{"books": [{"title": "Anna Karenina", "lent": true},
                      {"title": "Resurrection", "lent": false},
                      {"title": "Ivanhoe", "lent": false}]}"#,
    )
    .unwrap();
    let path = file.to_str().unwrap().to_string();
    (dir, path)
}

/// The command line of a run. A query that opens with an expression
/// head reads no source, and the tool tells of one named beside it
/// (SOURCE_UNREAD): such a query is run with none, the sources that
/// follow it on the line left out.
fn command_line<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let head = |a: &&str| {
        let a = a.trim_start();
        a.starts_with('=')
            || ((a.starts_with("def ") || a.starts_with("macro ")) && quarb::opens_with_head(a))
    };
    // (an environment is no source: `sh=shell:`, `u=exec:DIR`)
    let environment = |a: &str| a.contains("=shell:") || a.contains("=exec:");
    match args.iter().rposition(head) {
        Some(query) if args[query + 1..].iter().all(|a| !a.starts_with('-')) => {
            let mut line = args[..=query].to_vec();
            line.extend(args[query + 1..].iter().copied().filter(|a| environment(a)));
            line
        }
        _ => args.to_vec(),
    }
}

/// The answer's lines and what was told beside it.
fn told(query: &str, file: &str) -> (Vec<String>, Vec<String>) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(command_line(&[query, file]))
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{query}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let lines = |bytes: &[u8]| -> Vec<String> {
        String::from_utf8_lossy(bytes)
            .lines()
            .map(str::to_string)
            .collect()
    };
    (lines(&out.stdout), lines(&out.stderr))
}

/// A line: the anchor its site, what it read, what the first most
/// likely meant, and the door.
fn line(anchor: &str, met: &str, meant: &str) -> String {
    format!(
        "warning NOT_AN_ID ({anchor}): '((!…))' is the node-id anchor, and {met}. An id is an \
         integer or a coordinate record{meant}. Spell it another way: qua man NOT_AN_ID"
    )
}

const NEGATION: &str = "; a negation in a group is written '(!x)', and a group around it takes \
                        a space after its first parenthesis, '( (!x) )'";

#[test]
fn a_doubled_group_around_a_negation_is_told() {
    let (_dir, f) = shelf("negation");
    // the books not lent, in one group: two of them
    let (rows, lines) = told("/books/*[(!::lent)]::title", &f);
    assert_eq!(rows, ["Resurrection", "Ivanhoe"]);
    assert_eq!(lines, [""; 0]);
    // in two it is the anchor, and answers none
    let (rows, lines) = told("/books/*[((!::lent))]::title", &f);
    assert_eq!(rows, [""; 0]);
    let three = line(
        "((!::lent))",
        "3 values it read are of a kind that is never an id (the first: a boolean true), which \
         name no node",
        NEGATION,
    );
    assert_eq!(lines, [three.clone()]);
    // the same in a value
    let (rows, lines) = told(
        "/books/* | %(::title; where = ((!::lent)) ? \"in\" : \"out\")",
        &f,
    );
    assert_eq!(
        rows,
        [
            "%(title = \"Anna Karenina\"; where = \"out\")",
            "%(title = \"Resurrection\"; where = \"out\")",
            "%(title = \"Ivanhoe\"; where = \"out\")",
        ]
    );
    assert_eq!(lines, [three]);
    // the group around the negation takes its space
    let (rows, lines) = told("= ( (!(3 > 9)) )", &f);
    assert_eq!(rows, ["true"]);
    assert_eq!(lines, [""; 0]);
    let (rows, lines) = told("= ((!(3 > 9)))", &f);
    assert_eq!(rows, ["null"]);
    assert_eq!(
        lines,
        [line(
            "((!(3 > 9)))",
            "1 value it read is of a kind that is never an id (a boolean false), which names no \
             node",
            NEGATION
        )]
    );
}

#[test]
fn every_kind_that_is_never_an_id_is_counted() {
    let (_dir, f) = shelf("kinds");
    for (query, met, meant) in [
        // a text that writes a number that is no whole one
        (
            "((!\"2.5\"))::title",
            "1 value it read is of a kind that is never an id (text \"2.5\"), which names no \
             node",
            "",
        ),
        // a whole float stands on no node either
        (
            "((!2.0))::title",
            "1 value it read is of a kind that is never an id (a number 2.0), which names no \
             node",
            "",
        ),
        (
            "((!\"abc\"))::title",
            "1 value it read is of a kind that is never an id (text \"abc\"), which names no \
             node",
            "",
        ),
        (
            "((!5_km))::title",
            "1 value it read is of a kind that is never an id (a quantity 5_km), which names no \
             node",
            "",
        ),
        // a record that holds no `id`, and one whose `id` is a text
        // that writes none
        (
            "((! %(title = \"x\")))::title",
            "1 value it read is of a kind that is never an id (a record %(title = \"x\")), \
             which names no node",
            "",
        ),
        (
            "((! %(id = \"five\")))::title",
            "1 value it read is of a kind that is never an id (text \"five\"), which names no \
             node",
            "",
        ),
    ] {
        let (rows, lines) = told(query, &f);
        assert_eq!(rows, [""; 0], "{query}");
        assert_eq!(lines.len(), 1, "{query}: {lines:?}");
        assert!(lines[0].contains(met), "{query}: {lines:?}");
        assert!(
            lines[0].ends_with(&format!(
                "An id is an integer or a coordinate record{meant}. Spell it another way: qua \
                 man NOT_AN_ID"
            )),
            "{query}: {lines:?}"
        );
    }
    // A TEXT THAT WRITES A WHOLE NUMBER IS THE ID IT WRITES, as it
    // is that number in a comparison (the user's ruling of
    // 2026-11-28: "agreed"): a coordinate that came back through a
    // CSV or a program's lines. Alone, in a record's `id`, in a
    // list. (The anchor stood on no node for it, and NOT_AN_ID
    // pointed at the cast.)
    for (query, answer) in [
        ("((!\"5\"))::title", vec!["Resurrection"]),
        ("((! %(id = \"5\")))::title", vec!["Resurrection"]),
        ("((!@(\"2\"; 8)))::title", vec!["Anna Karenina", "Ivanhoe"]),
        ("((!(\"5\" | number)))::title", vec!["Resurrection"]),
        // one no node carries, and a negative one, are silent as the
        // integers they write are
        ("((!\"999\"))::title", vec![]),
        ("((!\"-3\"))::title", vec![]),
    ] {
        let (rows, lines) = told(query, &f);
        assert_eq!(rows, answer, "{query}");
        assert_eq!(lines, [""; 0], "{query}");
    }
    // a list is read item by item: the ids stand, the other is told
    let (rows, lines) = told("((!@(2; true; 8)))::title", &f);
    assert_eq!(rows, ["Anna Karenina", "Ivanhoe"]);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains("1 value it read is of a kind that is never an id (a boolean true)"),
        "{lines:?}"
    );
}

#[test]
fn an_id_no_node_carries_and_a_null_stay_quiet() {
    let (_dir, f) = shelf("quiet");
    for (query, answer) in [
        // an id, a list of them, a coordinate record, a node held
        ("((!2))::title", vec!["Anna Karenina"]),
        ("((!@(2; 8)))::title", vec!["Anna Karenina", "Ivanhoe"]),
        ("((! %(id = 5)))::title", vec!["Resurrection"]),
        ("/books/*[1] | .b | ((!$.b))::title", vec!["Anna Karenina"]),
        // a stale coordinate, a negative one, a null, a record whose
        // `id` is null, an empty list: no node, and nothing to tell
        ("((!999))::title", vec![]),
        ("((!-3))::title", vec![]),
        ("((!null))::title", vec![]),
        ("((! %(id = null)))::title", vec![]),
        ("((!@()))::title", vec![]),
    ] {
        let (rows, lines) = told(query, &f);
        assert_eq!(rows, answer, "{query}");
        assert_eq!(lines, [""; 0], "{query}");
    }
}

#[test]
fn the_page_behind_the_door() {
    let page = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(["man", "NOT_AN_ID"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(page.status.success());
    let page = String::from_utf8_lossy(&page.stdout).to_string();
    assert!(page.starts_with("NOT_AN_ID — warning, spec"), "{page}");
    assert!(page.contains("`( (!x) )`"), "{page}");
}

/// One small source for every reading of a file a test can write,
/// in one directory: the mount strings that read them.
fn readings(tag: &str) -> (PathBuf, Vec<String>) {
    let dir = std::env::temp_dir().join(format!("quarb-minted-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("shelf/epic")).unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    write(
        "b.csv",
        "title,year\nIliad,-750\nAeneid,-19\nOdyssey,-725\n",
    );
    write("d.tsv", "title\tyear\nIliad\t-750\nAeneid\t-19\n");
    write(
        "n.md",
        "# Homer\n\nSing, goddess, the wrath of Achilles. It was long ago.\n\n- one\n- two\n",
    );
    write(
        "shelf.json",
        "{\"shelf\": [{\"t\": \"Iliad\"}, {\"t\": \"Aeneid\"}]}\n",
    );
    write("s.jsonl", "{\"t\": \"Iliad\"}\n{\"t\": \"Aeneid\"}\n");
    write("s.yaml", "shelf:\n  - t: Iliad\n  - t: Aeneid\n");
    write("s.toml", "[shelf]\nt = \"Iliad\"\n");
    write("r.xml", "<r><a>1</a><a>2</a></r>\n");
    write(
        "p.html",
        "<html><body><p>Sing, goddess.</p><table><tr><td>a</td></tr></table></body></html>\n",
    );
    write(
        "t.tex",
        "\\documentclass{article}\n\\begin{document}\n\\section{Homer}\nSing, goddess.\n\
         \\end{document}\n",
    );
    write(
        "i.conllu",
        "# sent_id = 1\n# text = Sing, goddess.\n\
         1\tSing\tsing\tVERB\t_\t_\t0\troot\t_\t_\n\
         2\t,\t,\tPUNCT\t_\t_\t1\tpunct\t_\t_\n\
         3\tgoddess\tgoddess\tNOUN\t_\t_\t1\tvocative\t_\t_\n\
         4\t.\t.\tPUNCT\t_\t_\t1\tpunct\t_\t_\n\n",
    );
    write(
        "w.tei.xml",
        "<TEI xmlns=\"http://www.tei-c.org/ns/1.0\"><text><body>\
         <p>Sing, goddess, the wrath of Achilles.</p></body></text></TEI>\n",
    );
    write(
        "shelf/epic/iliad.md",
        "# Iliad\n\nSing, goddess, the wrath.\n",
    );
    write(
        "box.mbox",
        "From homer@example.org Thu Jan  1 00:00:00 1970\n\
         From: homer@example.org\nSubject: Iliad\nMessage-ID: <1@example.org>\n\n\
         Sing, goddess.\n\n\
         From virgil@example.org Thu Jan  1 00:00:00 1970\n\
         From: virgil@example.org\nSubject: Aeneid\nMessage-ID: <2@example.org>\n\n\
         Arms and the man.\n",
    );
    let at = |name: &str| dir.join(name).to_str().unwrap().to_string();
    let mut targets: Vec<String> = [
        "b.csv",
        "d.tsv",
        "n.md",
        "shelf.json",
        "s.jsonl",
        "s.yaml",
        "s.toml",
        "r.xml",
        "p.html",
        "shelf",
    ]
    .iter()
    .map(|name| at(name))
    .collect();
    for (reading, name) in [
        ("lines", "n.md"),
        ("text", "n.md"),
        ("corpus", "n.md"),
        ("text", "p.html"),
        ("text", "t.tex"),
        ("corpus", "i.conllu"),
        ("lit", "w.tei.xml"),
        ("text", "shelf"),
        ("mail", "box.mbox"),
    ] {
        targets.push(format!("{reading}:{}", at(name)));
    }
    (dir, targets)
}

/// The answer's lines of a query over several mount strings.
fn answered(query: &str, targets: &[String]) -> Vec<String> {
    answered_with(&[], query, targets)
}

/// The same, under the tool's options.
fn answered_with(options: &[&str], query: &str, targets: &[String]) -> Vec<String> {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(options)
        .arg(query)
        .args(targets)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{query} over {targets:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .collect()
}

/// The anchor over a list of ids: how many of them are nodes.
fn standing(ids: &[String], targets: &[String]) -> String {
    let anchor = format!("((!@({}))) @| count", ids.join("; "));
    answered(&anchor, targets).join("\n")
}

// The bits of a text reading's virtual ids: a sentence or a token
// of a block's tier, an annotated token's row. (A directory numbers
// the nodes of the documents it holds under the first of them too.)
const VIRTUAL: u64 = 1 << 55;
const TOKEN: u64 = 1 << 54;
const ANNOTATED: u64 = 1 << 53;

/// Ids none of the small sources minted, in the shapes an id takes.
fn never_minted() -> Vec<u64> {
    vec![
        // past every arena
        99_999,
        (1 << 40) | 1,
        // a sentence and a token of a block that is not there
        VIRTUAL | (99_999 << 20),
        VIRTUAL | TOKEN | (99_999 << 20) | 7,
        // a sentence and a token past the last of the first blocks
        VIRTUAL | (1 << 20) | 99_999,
        VIRTUAL | TOKEN | (1 << 20) | 999_999,
        VIRTUAL | (2 << 20) | 99_999,
        VIRTUAL | TOKEN | (2 << 20) | 999_999,
        // an annotated token's row past the last
        VIRTUAL | ANNOTATED | 99_999,
        // a virtual id under bits no id carries
        (1 << 62) | VIRTUAL | (1 << 20),
        i64::MAX as u64,
    ]
}

/// "An id the adapter never minted yields no node" (spec, the
/// node-id anchor), in every reading: each stands on every node it
/// lists and on no other id. (The guard was the trait's default for
/// a table of rows, for lines, for a mailbox and for the text
/// readings: it asks a node's name and its parent, which those
/// answer for any id by arithmetic, so `((!99999))` over a table of
/// three rows was a row with no cells. The review of 2026-12-17,
/// graph B11; the table and the lines as they are streamed, and
/// the mailbox, found in the fix round.)
#[test]
fn the_anchor_stands_on_what_a_reading_minted_and_on_no_other_id() {
    let (_dir, targets) = readings("alone");
    let foreign: Vec<String> = never_minted().iter().map(u64::to_string).collect();
    for target in &targets {
        let one = std::slice::from_ref(target);
        let minted = answered("//* | :id", one);
        assert!(!minted.is_empty(), "{target}: no node listed");
        // (A node inside a document that a directory holds is
        // numbered as a run meets it, above the directory's own
        // nodes: its id is that run's, and the next run has not met
        // it. The directory's own nodes are held here.)
        let minted: Vec<String> = if target.ends_with("shelf") {
            minted
                .into_iter()
                .filter(|id| id.parse::<u64>().unwrap() & VIRTUAL == 0)
                .collect()
        } else {
            minted
        };
        assert!(!minted.is_empty(), "{target}: no node of its own");
        assert_eq!(
            standing(&minted, one),
            minted.len().to_string(),
            "{target}: every node it lists is a node"
        );
        if standing(&foreign, one) != "0" {
            let taken: Vec<&String> = foreign
                .iter()
                .filter(|id| standing(std::slice::from_ref(id), one) != "0")
                .collect();
            panic!("{target}: ids never minted that stand as nodes: {taken:?}");
        }
    }
}

/// A document streamed is read one line, one item, one child at a
/// time, and an id carries that one's number above its node's own:
/// the first node of a line, of an item or of a child the file does
/// not hold is no node, and neither is the wrapping a child is
/// parsed in. (Each took any number, by arithmetic, as the table of
/// rows did. Found beside graph B11, in the fix round.)
#[test]
fn the_anchor_stands_on_no_other_id_of_a_streamed_document() {
    let (dir, _) = readings("streamed");
    let at = |name: &str| dir.join(name).to_str().unwrap().to_string();
    std::fs::write(
        dir.join("a.json"),
        "[{\"t\": \"Iliad\"}, {\"t\": \"Aeneid\"}, {\"t\": \"Odyssey\"}]\n",
    )
    .unwrap();
    let part = |n: u64, local: u64| ((n << 32) | local).to_string();
    let standing_in = |ids: &[String], target: &String| {
        let anchor = format!("((!@({}))) @| count", ids.join("; "));
        answered_with(&["--stream"], &anchor, std::slice::from_ref(target)).join("\n")
    };
    for name in ["s.jsonl", "a.json", "shelf.json", "r.xml"] {
        let target = at(name);
        let minted = answered_with(&["--stream"], "//* | :id", std::slice::from_ref(&target));
        // streamed: a part's nodes are numbered above the document's
        assert!(
            minted
                .iter()
                .any(|id| id.parse::<u64>().unwrap() >> 32 == 1),
            "{name} is not streamed: {minted:?}"
        );
        assert_eq!(
            standing_in(&minted, &target),
            minted.len().to_string(),
            "{name}: every node it lists is a node"
        );
        let mut foreign: Vec<String> = never_minted().iter().map(u64::to_string).collect();
        // the first nodes of a part the file does not hold, and what
        // stands under no part
        for local in [0, 1, 2, 3] {
            foreign.push(part(100_000, local));
            foreign.push(part(9, local));
        }
        foreign.push(part(1, 99_999));
        // a part's own wrapping: the root of its arbor
        foreign.push(part(1, 0));
        if name == "r.xml" {
            // and the document element's copy around a child
            foreign.push(part(1, 1));
        }
        let taken: Vec<&String> = foreign
            .iter()
            .filter(|id| standing_in(std::slice::from_ref(id), &target) != "0")
            .collect();
        assert!(
            taken.is_empty(),
            "{name}: ids never minted that stand as nodes: {taken:?}"
        );
    }
}

/// And under several mounts, where an id carries its mount's number
/// above the adapter's own: a row past the table's last, a sentence
/// of no block, and a mount that is not there are no nodes. (The
/// last ended the process: the mount table indexed its mounts by a
/// number it had not checked. The same review, graph B1.)
#[test]
fn the_anchor_under_several_mounts_stands_on_no_other_id() {
    let (dir, _) = readings("mounted");
    let at = |name: &str| dir.join(name).to_str().unwrap().to_string();
    let targets = [
        format!("a={}", at("b.csv")),
        format!("b=corpus:{}", at("n.md")),
    ];
    let minted = answered("//* | :id", &targets);
    assert!(minted.len() > 3, "{minted:?}");
    assert_eq!(standing(&minted, &targets), minted.len().to_string());
    let mount = |m: u64, id: u64| ((m << 56) | id).to_string();
    let foreign = [
        mount(1, 99_999),
        mount(1, VIRTUAL | (1 << 20)),
        mount(2, 99_999),
        mount(2, VIRTUAL | (99_999 << 20)),
        mount(2, VIRTUAL | TOKEN | (1 << 20) | 999_999),
        mount(3, 1),
        mount(64, 1),
        mount(127, 1),
        99_999.to_string(),
    ];
    for id in &foreign {
        assert_eq!(
            standing(std::slice::from_ref(id), &targets),
            "0",
            "{id} is no node"
        );
    }
}
