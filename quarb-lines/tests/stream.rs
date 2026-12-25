//! The lines of a file streamed ([`LinesStream::open`]): one pass
//! over the bytes records where each line begins and which lines
//! are blank, and a line's text is read from the file when a step
//! reaches it. The nodes and their answers are the whole reading's
//! ([`LinesAdapter::parse`]); what the stream adds is what it leaves
//! unread.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use quarb::{ArborAdapter, Confidence, Latency, NodeId, PlanAxis, StepPlan, Value};
use quarb_lines::{LinesAdapter, LinesStream};

/// The opening of the Iliad in five lines, the second indented and
/// the third blank.
const PROEM: &str = "\
Sing, goddess, the wrath of Achilles,
  son of Peleus.

The wrath that brought
ten thousand griefs.
";

/// A roll of twelve thousand lines, some 300 KiB: a ship to a line,
/// every ninth line empty and every thirteenth of the others spaces
/// and a tab, the lines ended in turn by a carriage return with a
/// line feed and by a line feed alone.
fn fleet() -> String {
    let mut roll = String::new();
    for k in 1..=12000 {
        if k % 9 == 0 {
            // an empty line
        } else if k % 13 == 0 {
            roll.push_str(" \t ");
        } else {
            roll.push_str(&format!("ship {k} of the Achaean fleet"));
        }
        roll.push_str(if k % 2 == 0 { "\n" } else { "\r\n" });
    }
    roll
}

/// A directory of the test's own under the temporary directory.
fn scratch(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-lines-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// `bytes` written as the file `name` of `dir` and opened as a
/// stream.
fn stream(dir: &Path, name: &str, bytes: &[u8]) -> LinesStream {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    LinesStream::open(&path).unwrap()
}

/// What a query answers over an adapter: its values as they print,
/// or its nodes by the paths `locator` prints.
fn answers(a: &impl ArborAdapter, locator: &dyn Fn(NodeId) -> String, query: &str) -> Vec<String> {
    match quarb::run(query, a).unwrap_or_else(|e| panic!("{query}: {e}")) {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(ns) => ns.into_iter().map(locator).collect(),
    }
}

fn streamed(s: &LinesStream, query: &str) -> Vec<String> {
    answers(s, &|n| s.locator(n), query)
}

fn whole(a: &LinesAdapter, query: &str) -> Vec<String> {
    answers(a, &|n| a.locator(n), query)
}

/// The stream with every read of a line's text from it noted.
struct Reads<'a> {
    stream: &'a LinesStream,
    read: RefCell<Vec<u64>>,
}

impl ArborAdapter for Reads<'_> {
    quarb::forward_arbor_adapter!(stream; except default_value);
    fn default_value(&self, node: NodeId) -> Option<Value> {
        self.read.borrow_mut().push(node.0);
        self.stream.default_value(node)
    }
}

/// What a query answers over the stream, and the lines whose text
/// it read from the file on the way, each named once, in the file's
/// order.
fn reads(s: &LinesStream, query: &str) -> (Vec<String>, Vec<u64>) {
    let noted = Reads {
        stream: s,
        read: RefCell::new(Vec::new()),
    };
    let answer = answers(&noted, &|n| s.locator(n), query);
    let mut read = noted.read.into_inner();
    read.sort_unstable();
    read.dedup();
    (answer, read)
}

// The same answers.

/// The stream answers every query as the whole reading does: the
/// tree, the traits, the keys, the ranges, a pattern, the paths and
/// the provenance.
#[test]
fn the_stream_answers_as_the_whole_reading() {
    let dir = scratch("same");
    let s = stream(&dir, "proem.txt", PROEM.as_bytes());
    let a = LinesAdapter::parse(PROEM);
    for q in [
        "^",
        "^ | :kind",
        "^ | :traits",
        "^ | :meta | json",
        "^ | %(:::n-lines; :::n-blank)",
        "^ | %(::n-lines; ::n-blank)",
        "/line",
        "/*",
        "//line @| count",
        "/line/*",
        "/* | :name @| unique",
        "/line | :kind @| unique",
        r#"/line | (:traits | join(" "))"#,
        "/line:: | json",
        "/line:: | cc",
        "/line:::n",
        "/line:::blank",
        "/line[2] | :meta | json",
        "/line[2] | :props | json",
        "/line[2] | %",
        "/line[::blank]:::n",
        "//line<blank>:::n",
        "//line<!blank> @| count",
        "/line | :index",
        "/line[-1]::",
        "/line[-5]",
        "/line[6]",
        "/line[0]",
        "/line[..2]::",
        "/line[-2..]::",
        "/line[2..4]:::n",
        "/line[::n > 1 && ::n < 4]:::n",
        "/line[2]>line | :::n",
        "/line[2]/..",
        r#"/line[:: *= "wrath"] | %(::n; text = ::)"#,
        "/line[:: == (/wrath/)]:::n",
        r"/line[:: == (/^\s+(?<kin>\w+) of (?<father>\w+)/)] | %+",
        r"/line:: | captures((/^(?<first>\w+)/))",
        "/line | :path",
        "/line | :provenance",
        "/line[3] | :dpid | json",
        "/line[3] | %(:source; :path; :instant; :dpid)",
        "/line @| reverse | ::",
        "/line @| sort_by(::) | :::n",
    ] {
        assert_eq!(streamed(&s, q), whole(&a, q), "{q}");
    }
    // and neither answers nothing
    assert_eq!(s.n_lines(), 5);
    assert_eq!(streamed(&s, "/line[2]::"), ["  son of Peleus."]);
    assert_eq!(
        streamed(&s, "^ | %(:::n-lines; :::n-blank)"),
        ["%(n-lines = 5; n-blank = 1)"]
    );
    assert_eq!(
        streamed(&s, r#"/line | (:traits | join(" ")) @| unique"#),
        ["line", "line blank"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The same over a file larger than the buffers the stream reads
/// through, its lines under the two ends, in the file's order and
/// out of it.
#[test]
fn a_large_file_streams_as_the_whole_reading() {
    let dir = scratch("large");
    let text = fleet();
    let s = stream(&dir, "fleet.txt", text.as_bytes());
    let a = LinesAdapter::parse(&text);
    for q in [
        "//line @| count",
        "^ | %(:::n-lines; :::n-blank)",
        "/line<blank> @| count",
        "/line[::blank] @| count",
        "/line[..3] | %(::n; text = ::)",
        "/line[12]::",
        "/line[::n = 11999]:: | json",
        "/line[::n > 11990]:::n",
        "/line[-2..]:: | json",
        "/line[..5][::blank] @| count",
        "/line:: | cc @| max",
        r"/line[:: == (/^ship 1200\d /)]:::n",
        "/line[:: == (/^ship 77 /)] | :path",
        "/line[11998..] | :provenance",
        "/line @| reverse @| [..3] | :: | json",
        "/line<!blank> @| sort_by(::) @| [..3] | :::n",
    ] {
        assert_eq!(streamed(&s, q), whole(&a, q), "{q}");
    }
    assert_eq!(s.n_lines(), 12000);
    assert_eq!(
        streamed(&s, "^ | %(:::n-lines; :::n-blank)"),
        ["%(n-lines = 12000; n-blank = 2154)"]
    );
    assert_eq!(
        streamed(&s, "/line[-2..]:: | json"),
        [r#"" \t ""#, r#""ship 12000 of the Achaean fleet""#]
    );
    assert_eq!(
        streamed(&s, "/line[:: == (/^ship 77 /)] | :path"),
        ["/line[77]"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// Line ends and the byte-order mark.

/// The stream ends a line where the whole reading does: at a line
/// feed, a carriage return before it taken off, the last line with
/// a line feed or without one, a lone carriage return left in the
/// text, a blank line counted.
#[test]
fn the_stream_ends_a_line_where_the_whole_reading_does() {
    let dir = scratch("ends");
    for (k, text) in [
        "Sing,\ngoddess.\n",
        "Sing,\ngoddess.",
        "Sing,\r\ngoddess.\r\n",
        "Sing,\r\ngoddess.\n",
        "Sing,\rgoddess.\n",
        "Sing,\r\r\n",
        "Sing,\n\ngoddess.\n",
        "Sing,\n\n",
        "\n",
        "\r\n",
        " \t\r\n",
        "Sing, goddess.",
        // a last line with no line feed keeps the carriage return
        // it ends in (the stream took it off)
        "Sing,\r",
        "Sing,\ngoddess.\r",
    ]
    .iter()
    .enumerate()
    {
        let s = stream(&dir, &format!("{k}.txt"), text.as_bytes());
        let a = LinesAdapter::parse(text);
        for q in [
            "/line:: | json",
            "^ | %(:::n-lines; :::n-blank)",
            "/line<blank>:::n",
            "/line | :path",
        ] {
            assert_eq!(streamed(&s, q), whole(&a, q), "{text:?}: {q}");
        }
    }
    let dos = stream(
        &dir,
        "dos.txt",
        b"Sing, goddess,\r\nthe wrath of Achilles.\r\n",
    );
    assert_eq!(
        streamed(&dos, "/line | %(::n; text = ::; len = (:: | cc))"),
        [
            r#"%(n = 1; text = "Sing, goddess,"; len = 14)"#,
            r#"%(n = 2; text = "the wrath of Achilles."; len = 22)"#
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A byte-order mark at the head of the file opens no line: the
/// text of the first line begins after it, and a first line that
/// holds nothing else is blank. The whole reading is handed its text
/// with the mark dropped at the source boundary, and answers the
/// same.
#[test]
fn a_byte_order_mark_opens_no_line() {
    let dir = scratch("mark");
    let marked = b"\xEF\xBB\xBFSing, goddess,\r\nthe wrath of Achilles.\r\n";
    let s = stream(&dir, "marked.txt", marked);
    assert_eq!(
        streamed(&s, "/line | %(::n; text = ::; len = (:: | cc))"),
        [
            r#"%(n = 1; text = "Sing, goddess,"; len = 14)"#,
            r#"%(n = 2; text = "the wrath of Achilles."; len = 22)"#
        ]
    );
    let blank_first = b"\xEF\xBB\xBF\r\nSing, goddess.\r\n";
    let s = stream(&dir, "blank-first.txt", blank_first);
    assert_eq!(
        streamed(&s, "/line:: | json"),
        [r#""""#, r#""Sing, goddess.""#]
    );
    assert_eq!(streamed(&s, "/line<blank>:::n"), ["1"]);
    for (name, bytes) in [("a.txt", &marked[..]), ("b.txt", &blank_first[..])] {
        let s = stream(&dir, name, bytes);
        let text = quarb::source::decode(bytes, None, |_| None).unwrap().text;
        let a = LinesAdapter::parse(&text);
        for q in [
            "/line:: | json",
            "/line:: | cc",
            "^ | %(:::n-lines; :::n-blank)",
        ] {
            assert_eq!(streamed(&s, q), whole(&a, q), "{name}: {q}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// An empty file streams its root and no line.
#[test]
fn an_empty_file_streams_a_root_and_no_line() {
    let dir = scratch("empty");
    let s = stream(&dir, "empty.txt", b"");
    assert_eq!(s.n_lines(), 0);
    assert_eq!(streamed(&s, "^ | :kind"), ["text"]);
    assert!(streamed(&s, "/line").is_empty());
    assert_eq!(streamed(&s, "/line @| count"), ["0"]);
    assert_eq!(streamed(&s, "//line @| count"), ["0"]);
    assert_eq!(
        streamed(&s, "^ | %(:::n-lines; :::n-blank)"),
        ["%(n-lines = 0; n-blank = 0)"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// What the stream leaves unread.

/// A line's text is read from the file when a step reaches the
/// line, and no other line's is. The first three lines of twelve
/// thousand read the text of three, whether a range picks them or a
/// command keeps them; the last line reads one; the lines' numbers
/// and their paths read none. A condition on the text is what reads
/// every line.
#[test]
fn a_prefix_reads_the_text_of_its_own_lines_and_no_other() {
    let dir = scratch("prefix");
    let s = stream(&dir, "fleet.txt", fleet().as_bytes());
    let first = [
        "ship 1 of the Achaean fleet",
        "ship 2 of the Achaean fleet",
        "ship 3 of the Achaean fleet",
    ];
    for q in [
        "/line[..3]::",
        "/*[..3]::",
        "/line @| first(3) | ::",
        "/line @| [..3] | ::",
    ] {
        let (answer, read) = reads(&s, q);
        assert_eq!(answer, first, "{q}");
        assert_eq!(read, [1, 2, 3], "{q}");
    }
    let (answer, read) = reads(&s, "/line[-1]::");
    assert_eq!(answer, ["ship 12000 of the Achaean fleet"]);
    assert_eq!(read, [12000]);
    let (answer, read) = reads(&s, "/line[5..7]:::n");
    assert_eq!(answer, ["5", "6", "7"]);
    assert!(read.is_empty(), "{read:?}");
    let (answer, read) = reads(&s, "/line[..3] | :path");
    assert_eq!(answer, ["/line[1]", "/line[2]", "/line[3]"]);
    assert!(read.is_empty(), "{read:?}");
    let (answer, read) = reads(&s, "/line[:: == (/^ship 77 /)]:::n");
    assert_eq!(answer, ["77"]);
    assert_eq!(read.len(), 12000);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The count of the lines, the totals and the blank lines are known
/// from the pass that opened the file: a query that asks for them
/// reads the text of no line.
#[test]
fn a_count_and_the_totals_read_no_line() {
    let dir = scratch("count");
    let s = stream(&dir, "fleet.txt", fleet().as_bytes());
    for (q, answer) in [
        ("/line @| count", "12000"),
        ("/* @| count", "12000"),
        ("//line @| count", "12000"),
        (
            "^ | %(:::n-lines; :::n-blank)",
            "%(n-lines = 12000; n-blank = 2154)",
        ),
        ("/line<blank> @| count", "2154"),
        ("/line<!blank> @| count", "9846"),
        ("/line[::blank] @| count", "2154"),
        ("/line[::n = 11999] | :path", "/line[11999]"),
    ] {
        let (answered, read) = reads(&s, q);
        assert_eq!(answered, [answer], "{q}");
        assert!(read.is_empty(), "{q}: {read:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A plain step from the root to its lines, by the name `line` or
/// by no name, is answered from what the pass recorded: with a
/// limit the first lines and no more, the count with no listing, and
/// an estimate that the limit bounds. A step that names another
/// node, tests a trait, searches the descendants or leaves from a
/// line is left to the engine.
#[test]
fn a_plain_step_from_the_root_is_answered_from_the_pass() {
    let dir = scratch("doors");
    let s = stream(&dir, "proem.txt", PROEM.as_bytes());
    let root = s.root();
    let step = |name: Option<&'static str>, limit: Option<usize>| StepPlan {
        axis: PlanAxis::Child,
        name,
        conjuncts: Vec::new(),
        traits: Vec::new(),
        limit,
        cap: Default::default(),
        order: None,
    };
    let selected = |from: NodeId, plan: &StepPlan| s.select(from, plan).map(|sel| sel.nodes);
    let first_three = vec![(NodeId(1), 1), (NodeId(2), 1), (NodeId(3), 1)];
    assert_eq!(
        selected(root, &step(Some("line"), Some(3))),
        Some(first_three.clone())
    );
    assert_eq!(selected(root, &step(None, Some(3))), Some(first_three));
    // a limit past the last line hands every line
    assert_eq!(
        selected(root, &step(Some("line"), Some(9))).map(|nodes| nodes.len()),
        Some(5)
    );
    let blank = StepPlan {
        traits: vec!["blank"],
        ..step(Some("line"), Some(3))
    };
    let below = StepPlan {
        axis: PlanAxis::Descendant,
        ..step(Some("line"), Some(3))
    };
    assert_eq!(selected(root, &step(Some("line"), None)), None);
    assert_eq!(selected(root, &step(Some("row"), Some(3))), None);
    assert_eq!(selected(root, &blank), None);
    assert_eq!(selected(root, &below), None);
    assert_eq!(selected(NodeId(2), &step(Some("line"), Some(3))), None);

    assert_eq!(s.count(root, &step(Some("line"), None)), Some(5));
    assert_eq!(s.count(root, &step(None, None)), Some(5));
    assert_eq!(s.count(root, &step(Some("row"), None)), None);
    assert_eq!(s.count(root, &blank), None);
    assert_eq!(s.count(NodeId(2), &step(Some("line"), None)), None);

    let bounded = s.estimate(&[], &step(Some("line"), Some(3))).unwrap();
    assert_eq!(bounded.nodes, (3, 3));
    assert_eq!(bounded.latency, Latency::Local);
    assert_eq!(bounded.confidence, Confidence::Bound);
    let all = s.estimate(&[], &step(Some("line"), None)).unwrap();
    assert_eq!(all.nodes, (5, 5));
    let past = s.estimate(&[], &step(Some("line"), Some(9))).unwrap();
    assert_eq!(past.nodes, (5, 5));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Lines asked for out of the file's order are read where they
/// stand, back and forward, and a line asked for twice answers the
/// same. No line stands before the first or after the last.
#[test]
fn lines_out_of_the_files_order_are_read_where_they_stand() {
    let dir = scratch("order");
    let text = fleet();
    let s = stream(&dir, "fleet.txt", text.as_bytes());
    let a = LinesAdapter::parse(&text);
    for k in [12000, 1, 6000, 6001, 6001, 2, 11999, 9, 13, 12000] {
        assert_eq!(
            s.default_value(NodeId(k)),
            a.default_value(NodeId(k)),
            "line {k}"
        );
    }
    assert_eq!(
        s.default_value(NodeId(6000)),
        Some(Value::Str("ship 6000 of the Achaean fleet".into()))
    );
    assert_eq!(s.default_value(NodeId(0)), None);
    assert_eq!(s.default_value(NodeId(12001)), None);
    assert_eq!(
        streamed(&s, "/line @| reverse @| [..3] | :: | json"),
        [
            r#""ship 12000 of the Achaean fleet""#,
            r#"" \t ""#,
            r#""ship 11998 of the Achaean fleet""#
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// A long line, and one outside ASCII.

/// A line of two hundred thousand characters, longer than the
/// buffers the stream reads through, is one line, whole, and the
/// line after it begins where it should.
#[test]
fn a_line_of_two_hundred_thousand_characters_streams_whole() {
    let dir = scratch("long");
    let long = "Sing, goddess. ".repeat(13333) + "wrath";
    let text = format!("Sing, goddess,\n{long}\nthe wrath.\n");
    let s = stream(&dir, "long.txt", text.as_bytes());
    assert_eq!(streamed(&s, "/line | (:: | cc)"), ["14", "200000", "10"]);
    assert_eq!(streamed(&s, "/line[3]::"), ["the wrath."]);
    assert_eq!(s.default_value(NodeId(2)), Some(Value::Str(long)));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A line's place in the file is counted in bytes and its length in
/// the answer in characters: two lines of Greek stream as they are
/// written.
#[test]
fn a_line_outside_ascii_streams_as_it_is_written() {
    let dir = scratch("greek");
    let greek = "μῆνιν ἄειδε θεὰ Πηληϊάδεω Ἀχιλῆος\n\
                 οὐλομένην, ἣ μυρί᾽ Ἀχαιοῖς ἄλγε᾽ ἔθηκε\n";
    let s = stream(&dir, "greek.txt", greek.as_bytes());
    assert_eq!(streamed(&s, "/line | (:: | cc)"), ["33", "38"]);
    assert_eq!(
        streamed(&s, "/line::"),
        [
            "μῆνιν ἄειδε θεὰ Πηληϊάδεω Ἀχιλῆος",
            "οὐλομένην, ἣ μυρί᾽ Ἀχαιοῖς ἄλγε᾽ ἔθηκε"
        ]
    );
    assert_eq!(streamed(&s, r#"/line[:: *= "ἄλγε"]:::n"#), ["2"]);
    let _ = std::fs::remove_dir_all(&dir);
}

// The path, and the file that does not open.

/// A streamed line prints its path as the whole reading does, and
/// the path read as a query finds that line again: in a long file
/// by its ordinal, in a file of one line by the name alone.
#[test]
fn the_streams_printed_path_reads_back_to_the_same_line() {
    let dir = scratch("path");
    let s = stream(&dir, "fleet.txt", fleet().as_bytes());
    assert_eq!(s.locator(s.root()), "/");
    for k in [1, 77, 12000] {
        let printed = s.locator(NodeId(k));
        assert_eq!(printed, format!("/line[{k}]"));
        match quarb::run(&printed, &s).unwrap() {
            quarb::QueryResult::Nodes(found) => assert_eq!(found, [NodeId(k)], "{printed}"),
            quarb::QueryResult::Values(vs) => panic!("{printed}: values {vs:?}"),
        }
        assert_eq!(
            streamed(&s, &format!("{printed} | :path")),
            [printed.as_str()]
        );
    }
    let one = stream(&dir, "one.txt", b"Sing, goddess.");
    assert_eq!(one.locator(NodeId(1)), "/line");
    assert_eq!(streamed(&one, "/line"), ["/line"]);
    assert_eq!(streamed(&one, "/line | :path"), ["/line"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The crate words no refusal of its own. A file that does not open
/// is the system's error, handed on as it is for the caller to word:
/// a missing file is not found, and a directory is no file of lines.
#[test]
fn a_file_that_does_not_open_is_the_systems_error() {
    let dir = scratch("open");
    let missing = LinesStream::open(&dir.join("nosuch.txt")).err().unwrap();
    assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);
    assert!(LinesStream::open(&dir).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Bytes that are no UTF-8 are no text of the stream: the open says
/// so by the kind of its error, and the caller reads the file whole,
/// by what it declares, or refuses it in the words it has. (They
/// were read with replacement characters and nothing said.)
#[test]
fn bytes_that_are_no_utf8_are_the_callers_to_read() {
    let dir = scratch("bytes");
    let path = dir.join("latin1.txt");
    std::fs::write(&path, b"Sing,\ngodde\xDFs.\n").unwrap();
    let e = LinesStream::open(&path).err().unwrap();
    assert_eq!(e.kind(), std::io::ErrorKind::InvalidData);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The stream defines no references, as the whole reading says of
/// itself. (It left the default, and a resolution answered no node
/// where the whole reading refuses it.)
#[test]
fn the_stream_defines_no_references() {
    let dir = scratch("refs");
    let s = stream(&dir, "a.txt", b"Sing,\ngoddess.\n");
    assert!(!s.resolves_references());
    assert!(!LinesAdapter::parse("Sing,\ngoddess.\n").resolves_references());
    let _ = std::fs::remove_dir_all(&dir);
}
