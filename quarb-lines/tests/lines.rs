//! The lines of a text held whole ([`LinesAdapter::parse`]), read
//! through the engine: the tree, what a line tells, the line ends,
//! a pattern over a line, and the path a line prints. The adapter
//! takes a text: the bytes of a file are decoded before it, at the
//! source boundary, and the tests of the byte-order mark and of the
//! encoding hold the two together.

use quarb::{ArborAdapter, NodeId, Value};
use quarb_lines::LinesAdapter;

/// The opening of the Iliad in five lines, the second indented and
/// the third blank.
const PROEM: &str = "\
Sing, goddess, the wrath of Achilles,
  son of Peleus.

The wrath that brought
ten thousand griefs.
";

/// What a query answers over `text`: its values as they print, or
/// its nodes by the paths the adapter prints.
fn answers(text: &str, query: &str) -> Vec<String> {
    let a = LinesAdapter::parse(text);
    match quarb::run(query, &a).unwrap_or_else(|e| panic!("{query}: {e}")) {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(ns) => ns.into_iter().map(|n| a.locator(n)).collect(),
    }
}

fn proem(query: &str) -> Vec<String> {
    answers(PROEM, query)
}

/// The nodes a query answers, by their ids.
fn nodes(a: &LinesAdapter, query: &str) -> Vec<NodeId> {
    match quarb::run(query, a).unwrap_or_else(|e| panic!("{query}: {e}")) {
        quarb::QueryResult::Nodes(ns) => ns,
        quarb::QueryResult::Values(vs) => panic!("{query}: values {vs:?}"),
    }
}

// The tree.

/// The root is the text: its kind and its one trait say so, and it
/// has no name and no value. Every line is its child, and a line
/// has no child of its own.
#[test]
fn the_root_is_the_text_and_every_line_is_its_child() {
    assert_eq!(proem("^"), ["/"]);
    assert_eq!(proem("^ | :kind"), ["text"]);
    assert_eq!(proem("^ | :traits"), ["text"]);
    assert_eq!(proem("^ | :name | json"), ["null"]);
    assert_eq!(proem("^:: | json"), ["null"]);
    let lines = ["/line[1]", "/line[2]", "/line[3]", "/line[4]", "/line[5]"];
    assert_eq!(proem("/line"), lines);
    assert_eq!(proem("/*"), lines);
    assert_eq!(proem("//line @| count"), ["5"]);
    assert_eq!(proem("//* @| count"), ["5"]);
    // a line is a leaf, one step under the root
    assert!(proem("/line/*").is_empty());
    assert_eq!(proem("/line | :is-leaf @| unique"), ["true"]);
    assert_eq!(proem("/line | :depth @| unique"), ["1"]);
    assert_eq!(proem("/line[2]/.."), ["/"]);
}

/// Every line is named `line` and is of the kind `line`, a blank
/// one too: `blank` is a trait beside the kind.
#[test]
fn every_line_is_named_line_and_is_of_the_kind_line() {
    assert_eq!(proem("/* | :name @| unique"), ["line"]);
    assert_eq!(proem("/line | :kind @| unique"), ["line"]);
    assert_eq!(
        proem(r#"/line[1] | %(:name; :index; kind = (:traits | join(" ")))"#),
        [r#"%(name = "line"; index = 1; kind = "line")"#]
    );
    // no line answers to another name
    assert!(proem("/row").is_empty());
}

/// `::` is the text of the line as it stands, leading spaces kept:
/// trimming is the query's to do. A blank line's value is the empty
/// text, and no null.
#[test]
fn a_lines_value_is_its_text_as_it_stands() {
    assert_eq!(
        proem("/line[1]::"),
        ["Sing, goddess, the wrath of Achilles,"]
    );
    assert_eq!(proem("/line[2]::"), ["  son of Peleus."]);
    assert_eq!(
        proem("/line[2] | %(text = ::)"),
        [r#"%(text = "  son of Peleus.")"#]
    );
    assert_eq!(proem("/line[2]:: | trim"), ["son of Peleus."]);
    assert_eq!(proem("/line[3]:: | json"), [r#""""#]);
    assert_eq!(proem("/line:: | cc"), ["37", "16", "0", "22", "20"]);
}

/// A line that holds nothing but spaces or tabs, or nothing at all,
/// carries the trait `blank` after its kind.
#[test]
fn a_line_of_nothing_but_spaces_carries_the_trait_blank() {
    assert_eq!(proem("//line<blank>:::n"), ["3"]);
    assert_eq!(proem("//line<!blank> @| count"), ["4"]);
    assert_eq!(proem("/line<line> @| count"), ["5"]);
    assert_eq!(
        proem(r#"/line | (:traits | join(" ")) @| unique"#),
        ["line", "line blank"]
    );
    let spaced = "Sing,\n   \n\t\n\ngoddess.\n";
    assert_eq!(answers(spaced, "/line<blank>:::n"), ["2", "3", "4"]);
    assert_eq!(
        answers(spaced, "^ | %(:::n-lines; :::n-blank)"),
        ["%(n-lines = 5; n-blank = 3)"]
    );
}

/// A line knows its number, counted from one, and whether it is
/// blank; the root knows the totals. `:meta` lists the keys each
/// answers, and neither answers the other's.
#[test]
fn a_line_tells_its_number_and_the_root_the_totals() {
    assert_eq!(proem("/line:::n"), ["1", "2", "3", "4", "5"]);
    assert_eq!(
        proem("/line:::blank"),
        ["false", "false", "true", "false", "false"]
    );
    assert_eq!(
        proem("/line[2] | :meta | json"),
        [r#"[":::n", ":::blank"]"#]
    );
    assert_eq!(
        proem("^ | %(:::n-lines; :::n-blank)"),
        ["%(n-lines = 5; n-blank = 1)"]
    );
    assert_eq!(
        proem("^ | :meta | json"),
        [r#"[":::n-lines", ":::n-blank"]"#]
    );
    assert_eq!(proem("/line[2]:::n-lines | json"), ["null"]);
    assert_eq!(proem("^:::n | json"), ["null"]);
}

/// A line has no property of its own but its text, which is its
/// default projection and so the property with the empty name (the
/// user's ruling of 2026-12-22 on the digests, AT3; until 0.80 it
/// listed nothing). Its two keys answer to two colons as well, and
/// so do the root's totals. A name that is no key answers null.
#[test]
fn a_line_has_no_properties_and_its_keys_answer_to_two_colons() {
    assert_eq!(proem("/line[2] | :props | json"), [r#"["::''"]"#]);
    assert_eq!(proem("/line[2] | %"), [r#"%("" = "  son of Peleus.")"#]);
    assert_eq!(proem("/line[2]::n"), ["2"]);
    assert_eq!(proem("/line[::blank]:::n"), ["3"]);
    assert_eq!(proem("/line[!::blank] @| count"), ["4"]);
    assert_eq!(
        proem("^ | %(::n-lines; ::n-blank)"),
        ["%(n-lines = 5; n-blank = 1)"]
    );
    assert_eq!(
        proem(r#"/line[:: *= "wrath"] | %(::n; text = ::)"#),
        [
            r#"%(n = 1; text = "Sing, goddess, the wrath of Achilles,")"#,
            r#"%(n = 4; text = "The wrath that brought")"#
        ]
    );
    assert_eq!(proem("/line[2]::nosuch | json"), ["null"]);
}

/// The lines stand in the order of the file: the ordinal among the
/// siblings is the line's number, the first and the last say so,
/// and a sibling step reaches the line after and the line before.
#[test]
fn the_lines_stand_in_the_order_of_the_file() {
    assert_eq!(proem("/line | :index"), ["1", "2", "3", "4", "5"]);
    assert_eq!(proem("/line @| reverse | :::n"), ["5", "4", "3", "2", "1"]);
    assert_eq!(proem("/line[:is-first-child]:::n"), ["1"]);
    assert_eq!(proem("/line[:is-last-child]:::n"), ["5"]);
    assert_eq!(proem("/line[2]>line | :::n"), ["3"]);
    assert_eq!(proem("/line[2]<line | :::n"), ["1"]);
}

/// An index picks a line by its ordinal, counted from one or from
/// the end, and past either end there is no line.
#[test]
fn an_index_picks_a_line_from_the_head_or_from_the_end() {
    assert_eq!(proem("/line[1]"), ["/line[1]"]);
    assert_eq!(proem("/line[5]"), ["/line[5]"]);
    assert_eq!(proem("/line[-1]"), ["/line[5]"]);
    assert_eq!(proem("/line[-1]::"), ["ten thousand griefs."]);
    assert_eq!(proem("/line[-5]"), ["/line[1]"]);
    for past in ["/line[6]", "/line[-6]", "/line[0]"] {
        assert!(proem(past).is_empty(), "{past}");
    }
}

/// A range picks the first lines, the last, or a run of them, and a
/// condition on the number does the same.
#[test]
fn a_range_picks_the_first_lines_the_last_and_a_run() {
    assert_eq!(
        proem("/line[..2]::"),
        ["Sing, goddess, the wrath of Achilles,", "  son of Peleus."]
    );
    assert_eq!(
        proem("/line[-2..]::"),
        ["The wrath that brought", "ten thousand griefs."]
    );
    assert_eq!(proem("/line[2..4]:::n"), ["2", "3", "4"]);
    assert_eq!(proem("/line[::n > 1 && ::n < 4]:::n"), ["2", "3"]);
}

/// The text and its lines are the nodes, and no id past the last
/// line is one.
#[test]
fn no_id_past_the_last_line_is_a_node() {
    let a = LinesAdapter::parse(PROEM);
    assert!((0..=5).all(|k| a.has_node(NodeId(k))));
    assert!(!a.has_node(NodeId(6)));
    assert!(!a.has_node(NodeId(99999)));
}

/// A text's lines refer to nothing: the adapter says that it
/// resolves no reference, so a resolution over a line is refused
/// and not answered with nothing.
#[test]
fn the_lines_refer_to_nothing() {
    let a = LinesAdapter::parse(PROEM);
    assert!(!a.resolves_references());
    let refusal = quarb::run("/line[2]::n-->", &a).unwrap_err().to_string();
    assert!(
        refusal.starts_with("refused: resolution follows references, and this source defines none"),
        "{refusal}"
    );
}

// Line ends.

/// A line ends at a line feed. The last line needs none, and none
/// after the last line makes no line.
#[test]
fn the_last_line_needs_no_line_feed_and_none_follows_it() {
    for text in ["Sing,\ngoddess.\n", "Sing,\ngoddess."] {
        assert_eq!(answers(text, "/line::"), ["Sing,", "goddess."], "{text:?}");
        assert_eq!(answers(text, "^:::n-lines"), ["2"], "{text:?}");
    }
}

/// A carriage return before the line feed is no part of the line,
/// in a text that ends every line so and in one that ends only some.
#[test]
fn a_carriage_return_before_the_line_feed_is_no_part_of_the_line() {
    let dos = "Sing, goddess,\r\nthe wrath of Achilles.\r\n";
    assert_eq!(
        answers(dos, "/line | %(::n; text = ::; len = (:: | cc))"),
        [
            r#"%(n = 1; text = "Sing, goddess,"; len = 14)"#,
            r#"%(n = 2; text = "the wrath of Achilles."; len = 22)"#
        ]
    );
    assert_eq!(
        answers("Sing,\r\ngoddess.\n", "/line:: | json"),
        [r#""Sing,""#, r#""goddess.""#]
    );
    // a blank line ended so is blank
    assert_eq!(
        answers("\r\n", "/line | %(text = ::; ::blank)"),
        [r#"%(text = ""; blank = true)"#]
    );
}

/// A carriage return with no line feed after it ends no line: it
/// stays in the text. Only the one before the line feed is taken.
#[test]
fn a_lone_carriage_return_ends_no_line() {
    assert_eq!(
        answers("Sing,\rgoddess.\n", "/line:: | json"),
        [r#""Sing,\rgoddess.""#]
    );
    assert_eq!(answers("Sing,\rgoddess.\n", "^:::n-lines"), ["1"]);
    assert_eq!(answers("Sing,\r\r\n", "/line:: | json"), [r#""Sing,\r""#]);
}

/// A line feed right after a line feed makes a line, blank and
/// counted, between two lines and at the end of the text.
#[test]
fn a_blank_line_is_a_line() {
    let between = "Sing,\n\ngoddess.\n";
    assert_eq!(
        answers(between, "/line:: | json"),
        [r#""Sing,""#, r#""""#, r#""goddess.""#]
    );
    assert_eq!(answers(between, "/line<blank>:::n"), ["2"]);
    assert_eq!(
        answers(between, "^ | %(:::n-lines; :::n-blank)"),
        ["%(n-lines = 3; n-blank = 1)"]
    );
    assert_eq!(
        answers("Sing,\n\n", "^ | %(:::n-lines; :::n-blank)"),
        ["%(n-lines = 2; n-blank = 1)"]
    );
    assert_eq!(
        answers("\n", "^ | %(:::n-lines; :::n-blank)"),
        ["%(n-lines = 1; n-blank = 1)"]
    );
}

/// A text of one line has one line, the first and the last at once.
#[test]
fn a_text_of_one_line_has_one_line() {
    let one = "Sing, goddess.";
    assert_eq!(answers(one, "^:::n-lines"), ["1"]);
    assert_eq!(answers(one, "/line[1]::"), ["Sing, goddess."]);
    assert_eq!(answers(one, "/line[-1]::"), ["Sing, goddess."]);
    assert_eq!(
        answers(one, "/line | %(:is-first-child; :is-last-child)"),
        ["%(is-first-child = true; is-last-child = true)"]
    );
}

/// An empty text has its root and no line.
#[test]
fn an_empty_text_has_a_root_and_no_line() {
    assert_eq!(answers("", "^"), ["/"]);
    assert_eq!(answers("", "^ | :kind"), ["text"]);
    assert!(answers("", "/line").is_empty());
    assert!(answers("", "/*").is_empty());
    assert_eq!(answers("", "//line @| count"), ["0"]);
    assert_eq!(
        answers("", "^ | %(:::n-lines; :::n-blank)"),
        ["%(n-lines = 0; n-blank = 0)"]
    );
}

// The source boundary before the lines.

/// A byte-order mark is dropped where the bytes become a text, at
/// the source boundary, so it is no part of the first line of the
/// text the adapter is handed.
#[test]
fn a_byte_order_mark_is_dropped_before_the_lines() {
    let marked = b"\xEF\xBB\xBFSing, goddess,\r\nthe wrath of Achilles.\r\n";
    let decoded = quarb::source::decode(marked, None, |_| None).unwrap();
    assert_eq!(decoded.decided_by.as_str(), "bom");
    assert_eq!(
        answers(&decoded.text, "/line[1] | %(text = ::; len = (:: | cc))"),
        [r#"%(text = "Sing, goddess,"; len = 14)"#]
    );
}

/// The encoding is the boundary's too: the adapter has no option of
/// its own, and a text in Latin-1 reads by its lines once the mount's
/// `?encoding=` has said what the bytes are.
#[test]
fn a_text_in_another_encoding_reads_once_it_is_decoded() {
    let latin = b"Moli\xe8re\nL'\xc9cole des femmes\n";
    let decoded = quarb::source::decode(latin, Some("latin1"), |_| None).unwrap();
    assert_eq!(
        answers(&decoded.text, "/line::"),
        ["Molière", "L'École des femmes"]
    );
}

/// Bytes that are no UTF-8, with no encoding said, are refused
/// before any line is made, and the refusal names the option.
#[test]
fn bytes_that_are_no_utf8_are_refused_with_the_option_named() {
    let latin = b"Moli\xe8re\nL'\xc9cole des femmes\n";
    let refusal = quarb::source::decode(latin, None, |_| None).unwrap_err();
    assert_eq!(
        refusal.to_string(),
        "not valid UTF-8 at byte 4 (no byte-order mark, no declaration); \
         say its encoding with ?encoding=LABEL"
    );
}

// A long line.

/// A line of two hundred thousand characters is one line, whole,
/// and the lines around it stand where they did.
#[test]
fn a_line_of_two_hundred_thousand_characters_is_one_line() {
    let long = "Sing, goddess. ".repeat(13333) + "wrath";
    let text = format!("Sing, goddess,\n{long}\nthe wrath.\n");
    assert_eq!(answers(&text, "/line | (:: | cc)"), ["14", "200000", "10"]);
    assert_eq!(answers(&text, "/line[3]::"), ["the wrath."]);
    assert_eq!(answers(&text, "^:::n-lines"), ["3"]);
    let a = LinesAdapter::parse(&text);
    assert_eq!(a.default_value(NodeId(2)), Some(Value::Str(long)));
}

// A pattern over a line.

/// A line's value is the text a pattern reads, indent and all. The
/// named groups of a match and the command `captures` are the
/// engine's, and a line gives them its text.
#[test]
fn a_pattern_reads_the_text_of_a_line() {
    assert_eq!(proem("/line[:: == (/wrath/)]:::n"), ["1", "4"]);
    assert_eq!(proem(r"/line[:: == (/^\s/)]:::n"), ["2"]);
    assert_eq!(
        proem(r"/line[:: == (/^\s+(?<kin>\w+) of (?<father>\w+)/)] | %+"),
        [r#"%(kin = "son"; father = "Peleus")"#]
    );
    assert_eq!(
        proem(r"/line:: | captures((/^(?<first>\w+)/))"),
        [
            r#"%(first = "Sing")"#,
            "%(first = null)",
            "%(first = null)",
            r#"%(first = "The")"#,
            r#"%(first = "ten")"#
        ]
    );
}

// The path and the identifier.

/// A line prints as its path: the name with its ordinal among the
/// lines, which is its number. The root prints as `/`.
#[test]
fn a_line_prints_its_path_with_its_ordinal() {
    assert_eq!(
        proem("/line | :path"),
        ["/line[1]", "/line[2]", "/line[3]", "/line[4]", "/line[5]"]
    );
    assert_eq!(proem("^ | :path"), ["/"]);
    let a = LinesAdapter::parse(PROEM);
    assert_eq!(a.locator(NodeId(0)), "/");
    assert_eq!(a.locator(NodeId(3)), "/line[3]");
}

/// The ordinal stands where the name repeats: the one line of a
/// text of one line prints with none.
#[test]
fn a_lone_line_prints_its_path_with_no_ordinal() {
    assert_eq!(answers("Sing, goddess.\n", "/line | :path"), ["/line"]);
    assert_eq!(
        LinesAdapter::parse("Sing, goddess.\n").locator(NodeId(1)),
        "/line"
    );
}

/// The path the adapter prints for a line is the one `:path`
/// answers, and read as a query it finds that line again.
#[test]
fn the_printed_path_reads_back_to_the_same_line() {
    for text in [PROEM, "Sing, goddess.\n"] {
        let a = LinesAdapter::parse(text);
        for line in a.children(a.root()) {
            let printed = a.locator(line);
            assert_eq!(nodes(&a, &printed), [line], "{printed}");
            assert_eq!(
                answers(text, &format!("{printed} | :path")),
                [printed.as_str()]
            );
        }
    }
}

/// A text gives its lines no identifier, so a line has none: its
/// number is an ordinal, and another reading may give it to another
/// line. A text held in memory knows no mount and no time either,
/// so a line's provenance string is its path alone.
#[test]
fn a_line_has_no_identifier_and_its_provenance_is_its_path() {
    assert_eq!(proem("/line[3] | :dpid | json"), ["null"]);
    assert_eq!(
        proem("/line[3] | %(:source; :path; :instant; :dpid)"),
        [r#"%(source = null; path = "/line[3]"; instant = null; dpid = null)"#]
    );
    assert_eq!(
        proem("/line | :provenance"),
        [
            "?/line[1]",
            "?/line[2]",
            "?/line[3]",
            "?/line[4]",
            "?/line[5]"
        ]
    );
    assert_eq!(proem("^ | :provenance"), ["?/"]);
}
