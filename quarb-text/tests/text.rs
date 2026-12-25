//! End-to-end tests: queries run through the engine against
//! text-level documents assembled from producer event streams.

use quarb_text::{Block, Container, TextModel};

fn values(model: &TextModel, query: &str) -> Vec<String> {
    match quarb::run(query, model).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        quarb::QueryResult::Nodes(_) => panic!("expected values"),
    }
}

fn nodes(model: &TextModel, query: &str) -> Vec<String> {
    let mut got: Vec<String> = match quarb::run(query, model).unwrap() {
        quarb::QueryResult::Nodes(ns) => ns.into_iter().map(|n| model.locator(n)).collect(),
        quarb::QueryResult::Values(_) => panic!("expected nodes"),
    };
    got.sort();
    got
}

fn outline() -> TextModel {
    TextModel::build(vec![
        Block::Paragraph {
            text: "Preamble.".into(),
        },
        Block::Heading {
            level: 1,
            lemma: "One".into(),
        },
        Block::Paragraph {
            text: "In one.".into(),
        },
        Block::Heading {
            level: 3,
            lemma: "Deep".into(),
        },
        Block::Paragraph {
            text: "In deep.".into(),
        },
        Block::Heading {
            level: 2,
            lemma: "Mid".into(),
        },
        Block::Paragraph {
            text: "In mid.".into(),
        },
        Block::Heading {
            level: 1,
            lemma: "Two".into(),
        },
        Block::Paragraph {
            text: "In two.".into(),
        },
    ])
}

/// The outline rule: a heading closes every open section at its
/// level or deeper, a skipped level (h1 → h3) nests directly, and
/// pre-heading content belongs to the document root.
#[test]
fn sections_derive_from_flat_headings() {
    let m = outline();
    assert_eq!(values(&m, "/section::lemma"), vec!["One", "Two"]);
    // The skipped-level h3 and the following h2 are siblings under
    // the h1: 2 < 3 closes "Deep", 2 > 1 keeps "One" open.
    assert_eq!(
        nodes(&m, "/section/section"),
        vec!["/section[1]/section[1]", "/section[1]/section[2]"]
    );
    assert_eq!(values(&m, "/section/section::lemma"), vec!["Deep", "Mid"]);
    assert_eq!(values(&m, "/section/section:::level"), vec!["3", "2"]);
    // Pre-heading content is root body, not a section's.
    assert_eq!(values(&m, "/paragraph::"), vec!["Preamble."]);
}

/// Bare `::` is the flattened prose of the subtree, lemma first.
#[test]
fn prose_flattens_with_lemma() {
    let m = outline();
    assert_eq!(
        values(&m, "/section[::lemma = \"Two\"]::"),
        vec!["Two\nIn two."]
    );
}

/// A heading inside an open container is decorative, not
/// sectioning: it lowers to a paragraph.
#[test]
fn heading_inside_container_lowers_to_paragraph() {
    let m = TextModel::build(vec![
        Block::Open {
            kind: Container::Blockquote,
            lemma: None,
        },
        Block::Heading {
            level: 2,
            lemma: "Decorative".into(),
        },
        Block::Paragraph {
            text: "Quoted.".into(),
        },
        Block::Close { hypograph: None },
    ]);
    assert_eq!(nodes(&m, "//section"), Vec::<String>::new());
    assert_eq!(
        values(&m, "/blockquote/paragraph::"),
        vec!["Decorative", "Quoted."]
    );
}

/// A blockquote's hypograph is its attribution — a property, and
/// the tail of the flattened prose.
#[test]
fn blockquote_hypograph() {
    let m = TextModel::build(vec![
        Block::Open {
            kind: Container::Blockquote,
            lemma: None,
        },
        Block::Paragraph {
            text: "Quoted wisdom.".into(),
        },
        Block::Close {
            hypograph: Some("— Sage".into()),
        },
    ]);
    assert_eq!(values(&m, "/blockquote::hypograph"), vec!["— Sage"]);
    assert_eq!(values(&m, "/blockquote::"), vec!["Quoted wisdom.\n— Sage"]);
}

/// Items take their flavor from the enclosing list; ordered items
/// carry taxis from the list's start; a tight item's inline text is
/// its own, a nested list is its child.
#[test]
fn lists_and_items() {
    let m = TextModel::build(vec![
        Block::Open {
            kind: Container::UnorderedList,
            lemma: None,
        },
        Block::Open {
            kind: Container::Item,
            lemma: None,
        },
        Block::Text {
            text: "alpha".into(),
        },
        Block::Close { hypograph: None },
        Block::Open {
            kind: Container::Item,
            lemma: None,
        },
        Block::Text {
            text: "beta".into(),
        },
        Block::Open {
            kind: Container::UnorderedList,
            lemma: None,
        },
        Block::Open {
            kind: Container::Item,
            lemma: None,
        },
        Block::Text {
            text: "beta-child".into(),
        },
        Block::Close { hypograph: None },
        Block::Close { hypograph: None },
        Block::Close { hypograph: None },
        Block::Close { hypograph: None },
        Block::Open {
            kind: Container::OrderedList { start: 3 },
            lemma: None,
        },
        Block::Open {
            kind: Container::Item,
            lemma: None,
        },
        Block::Text {
            text: "third".into(),
        },
        Block::Close { hypograph: None },
        Block::Open {
            kind: Container::Item,
            lemma: None,
        },
        Block::Text {
            text: "fourth".into(),
        },
        Block::Close { hypograph: None },
        Block::Close { hypograph: None },
    ]);
    assert_eq!(
        values(&m, "/unordered-list/unordered-item::"),
        vec!["alpha", "beta\nbeta-child"]
    );
    assert_eq!(
        nodes(&m, "//unordered-item/unordered-list/unordered-item"),
        vec!["/unordered-list/unordered-item[2]/unordered-list/unordered-item"]
    );
    assert_eq!(values(&m, "//ordered-item::taxis"), vec!["3", "4"]);
}

/// Table denormalization: an ordered list with the `<table>` trait,
/// caption as lemma, rows as ordered items (taxis = row number),
/// cells as `Header: value` unordered items, empty cells skipped.
#[test]
fn tables_denormalize_to_nested_lists() {
    let m = TextModel::build(vec![Block::Table {
        lemma: Some("Crew".into()),
        headers: Some(vec!["Name".into(), "Role".into()]),
        rows: vec![
            vec!["Alice".into(), "captain".into()],
            vec!["Bob".into(), "".into()],
        ],
    }]);
    assert_eq!(nodes(&m, "//*<tabula>"), vec!["/ordered-list"]);
    assert_eq!(values(&m, "/ordered-list::lemma"), vec!["Crew"]);
    assert_eq!(values(&m, "//ordered-item::taxis"), vec!["1", "2"]);
    assert_eq!(
        values(&m, "//unordered-item::"),
        vec!["Name: Alice", "Role: captain", "Name: Bob"]
    );
}

/// A headerless table keeps bare cell text.
#[test]
fn headerless_table_keeps_bare_cells() {
    let m = TextModel::build(vec![Block::Table {
        lemma: None,
        headers: None,
        rows: vec![vec!["Alice".into(), "captain".into()]],
    }]);
    assert_eq!(values(&m, "//unordered-item::"), vec!["Alice", "captain"]);
}

/// Plain text: blank-line-separated paragraphs, each collapsed to
/// one line.
#[test]
fn plain_text_paragraphs() {
    let m = TextModel::parse_plain("One line\nsame paragraph.\n\n   \nSecond paragraph.\n");
    assert_eq!(
        values(&m, "/paragraph::"),
        vec!["One line same paragraph.", "Second paragraph."]
    );
    assert_eq!(nodes(&m, "//section"), Vec::<String>::new());
}

/// Ruling #25: the column name is the cell's `::lemma` — property
/// projection, not folded text — and rows/cells carry traits.
#[test]
fn cells_are_addressable_by_lemma() {
    let m = TextModel::build(vec![Block::Table {
        lemma: Some("Crew".into()),
        headers: Some(vec!["Name".into(), "Role".into()]),
        rows: vec![
            vec!["Alice".into(), "captain".into()],
            vec!["Bob".into(), "cook".into()],
        ],
    }]);
    // Address a cell by its column name, no regex in sight.
    assert_eq!(
        values(&m, "//*<cell>[::lemma = \"Role\"]::"),
        vec!["Role: captain", "Role: cook"]
    );
    // Scope by row, read by column.
    assert_eq!(
        values(&m, "//*<row>[::taxis = 2]/*/*[::lemma = \"Name\"]::"),
        vec!["Name: Bob"]
    );
    // The flattened prose still reads `lemma: value` byte for byte.
    assert_eq!(
        values(&m, "//*<cell>[::lemma = \"Name\"]::lemma"),
        vec!["Name", "Name"]
    );
}

/// A per-cell label (a row's `th`, the infobox dialect) wins over
/// positional headers and lands as the lemma.
#[test]
fn row_labels_become_cell_lemmas() {
    let m = TextModel::build(vec![Block::Table {
        lemma: None,
        headers: None,
        rows: vec![vec![quarb_text::Cell {
            label: Some("Location".into()),
            text: "Campion".into(),
            ..Default::default()
        }]],
    }]);
    assert_eq!(values(&m, "//*<cell>::lemma"), vec!["Location"]);
    assert_eq!(values(&m, "//*<cell>::"), vec!["Location: Campion"]);
}

/// An item's lemma is inline: `lemma: prose` — the flatten rule
/// that makes a lemma'd list read as definitions.
#[test]
fn item_lemma_flattens_inline() {
    let m = TextModel::build(vec![
        Block::Open {
            kind: Container::UnorderedList,
            lemma: None,
        },
        Block::Open {
            kind: Container::Item,
            lemma: Some("emu".into()),
        },
        Block::Paragraph {
            text: "a large flightless bird".into(),
        },
        Block::Close { hypograph: None },
        Block::Close { hypograph: None },
    ]);
    assert_eq!(
        values(&m, "//unordered-item::"),
        vec!["emu: a large flightless bird"]
    );
    assert_eq!(values(&m, "//unordered-item::lemma"), vec!["emu"]);
}

/// The serialization commands: `| markdown` / `| html` / `| atrep`
/// render a node's subtree through the koine renderer — the
/// export button and the pipe are the same verb.
#[test]
fn serialization_commands_render_subtrees() {
    let m = TextModel::build(vec![
        Block::Heading {
            level: 2,
            lemma: "The \"war\"".into(),
        },
        Block::Paragraph {
            text: "Machine guns were requested.".into(),
        },
        Block::Heading {
            level: 3,
            lemma: "First attempt".into(),
        },
        Block::Paragraph {
            text: "The birds split into small groups.".into(),
        },
    ]);
    assert_eq!(
        values(&m, r#"//section[::lemma == (/war/)] | markdown"#),
        vec![
            "## The \"war\"\n\nMachine guns were requested.\n\n### First attempt\n\nThe birds split into small groups."
        ]
    );
    assert_eq!(
        values(&m, r#"//section[::lemma = "First attempt"] | html"#),
        vec!["<h3>First attempt</h3>\n\n<p>The birds split into small groups.</p>"]
    );
    // litogramma: dialektos declaration, relative section depth,
    // explicit close markers.
    assert_eq!(
        values(&m, r#"//section[::lemma = "First attempt"] | atrep"#),
        vec!["@@@!litogramma\n\n@# First attempt\n\nThe birds split into small groups.\n\n#@"]
    );
}

/// litogramma forms: the epigraph quote, the definition list for
/// lemma'd items, verbatim with a language genos.
#[test]
fn atrep_emits_litogramma_forms() {
    let m = TextModel::build(vec![
        Block::Open {
            kind: Container::Blockquote,
            lemma: None,
        },
        Block::Paragraph {
            text: "Invulnerable as tanks.".into(),
        },
        Block::Close {
            hypograph: Some("Major Meredith".into()),
        },
        Block::Table {
            lemma: None,
            headers: None,
            rows: vec![vec![
                quarb_text::Cell {
                    label: Some("Date".into()),
                    text: "2 November 1932".into(),
                    ..Default::default()
                },
                quarb_text::Cell {
                    label: Some("Outcome".into()),
                    text: "Minimal impact".into(),
                    ..Default::default()
                },
            ]],
        },
        Block::Verbatim {
            lang: Some("rust".into()),
            text: "fn main() {}".into(),
        },
    ]);
    let out = &values(&m, "^ | atrep")[0];
    assert!(out.starts_with("@@@!litogramma\n"), "{out}");
    assert!(
        out.contains("@\"/\nInvulnerable as tanks.\n/\"@ Major Meredith"),
        "{out}"
    );
    assert!(
        out.contains("@:: Date\n@;\n2 November 1932\n;@\n::@"),
        "{out}"
    );
    assert!(out.contains("@@@\"\nfn main() {}\n\"@@@.rust"), "{out}");
}

/// The atrep parse gate: what `| atrep` emits, atrep's own parser
/// accepts. Env-gated: needs ATREP_BIN and LITOGRAMMA_DIA.
#[test]
fn atrep_output_parses() {
    let (Ok(bin), Ok(dia)) = (std::env::var("ATREP_BIN"), std::env::var("LITOGRAMMA_DIA")) else {
        eprintln!("skip: set ATREP_BIN && LITOGRAMMA_DIA to run the parse gate");
        return;
    };
    let m = TextModel::build(vec![
        Block::Heading {
            level: 2,
            lemma: "Aftermath".into(),
        },
        Block::Paragraph {
            text: "The emus prevailed.".into(),
        },
        Block::Open {
            kind: Container::UnorderedList,
            lemma: None,
        },
        Block::Open {
            kind: Container::Item,
            lemma: None,
        },
        Block::Text {
            text: "a bounty system".into(),
        },
        Block::Close { hypograph: None },
        Block::Close { hypograph: None },
    ]);
    let doc = &values(&m, "^ | atrep")[0];
    let dir = std::env::temp_dir().join("quarb-atrep-gate");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(&dia, dir.join("litogramma.dia")).unwrap();
    let path = dir.join("gate.atd");
    std::fs::write(&path, format!("{doc}\n")).unwrap();
    let out = std::process::Command::new(&bin)
        .arg("check")
        .arg(&path)
        .output()
        .expect("run atrep check");
    assert!(
        out.status.success(),
        "atrep rejected the emission:\n{}\n---\n{doc}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Ruling #27: `::grammata` (the body between lemma and
/// hypograph) and the friendly aliases — `::title`, `::body`,
/// `::attribution`, `::ord` — answered beside the Greek.
#[test]
fn grammata_and_the_friendly_aliases() {
    let m = TextModel::build(vec![
        Block::Heading {
            level: 2,
            lemma: "Aftermath".into(),
        },
        Block::Paragraph {
            text: "The emus prevailed.".into(),
        },
        Block::Table {
            lemma: None,
            headers: None,
            rows: vec![vec![quarb_text::Cell {
                label: Some("Outcome".into()),
                text: "Emu victory".into(),
                ..Default::default()
            }]],
        },
        Block::Open {
            kind: Container::Blockquote,
            lemma: None,
        },
        Block::Paragraph {
            text: "Invulnerable as tanks.".into(),
        },
        Block::Close {
            hypograph: Some("Major Meredith".into()),
        },
    ]);
    // A section's grammata is its body without the title.
    assert_eq!(
        values(
            &m,
            "//section[::lemma = \"Aftermath\"]::grammata @| [1] | [$_ == (/^The emus/)] @| count"
        ),
        vec!["1"]
    );
    // A cell's body is the value without the label fold.
    assert_eq!(values(&m, "//*<cell>::grammata"), vec!["Emu victory"]);
    assert_eq!(values(&m, "//*<cell>::body"), vec!["Emu victory"]);
    // Aliases answer beside the Greek, wherever properties go.
    assert_eq!(values(&m, "//*<cell>::title"), vec!["Outcome"]);
    assert_eq!(
        values(&m, "//section[::title = \"Aftermath\"]::lemma"),
        vec!["Aftermath"]
    );
    assert_eq!(
        values(&m, "//blockquote::attribution"),
        vec!["Major Meredith"]
    );
    assert_eq!(
        values(&m, "//blockquote::grammata"),
        vec!["Invulnerable as tanks."]
    );
    assert_eq!(values(&m, "//*<row>[::ord = 1]::taxis"), vec!["1"]);
}

/// Ruling #29: a closed-surface adapter answers its annotations
/// at `::` too — data first, alias only when the node has no
/// such property, and core metadata never aliased.
#[test]
fn closed_surface_adapters_alias_their_metadata() {
    let m = TextModel::build(vec![
        Block::Heading {
            level: 3,
            lemma: "Aftermath".into(),
        },
        Block::Verbatim {
            lang: Some("rust".into()),
            text: "fn main() {}".into(),
        },
    ]);
    // The annotation answers at either depth.
    assert_eq!(values(&m, "//section::level"), vec!["3"]);
    assert_eq!(values(&m, "//section:::level"), vec!["3"]);
    assert_eq!(values(&m, "//verbatim::lang"), vec!["rust"]);
    // Predicates see the alias too.
    assert_eq!(
        values(&m, "//section[::level = 3]::lemma"),
        vec!["Aftermath"]
    );
    // An undeclared metadata key stays four-colon only.
    assert_eq!(values(&m, "//section::nonesuch"), vec![""]);
    // Core metadata is never aliased: `::name` is not `:name`.
    let names = values(&m, "//section | %(data = ::name; core = :name)");
    assert!(names[0].contains("data = null"), "{names:?}");
}

/// A stored node's `:::at` (a callout's, a milestone's, a span's)
/// counts characters of its block's prose, as a token's `:::at` and
/// `:::end` do and as `substr` counts (the user's word of 2026-11-27
/// on a callout's offset: "make sure it is the same offset that
/// substr uses"). It answered the bytes a producer hands over: 10
/// after `“Behold,`, eight characters, so the token that ends at the
/// callout was not found by its end.
#[test]
fn a_callouts_offset_counts_characters_as_its_tokens_do() {
    use quarb_text::NoteFamily;
    let callout = |onym: &str, before: &str| Block::NoteRef {
        onym: onym.into(),
        family: Some(NoteFamily::Footnote),
        margin: false,
        at: Some(before.len() as u32),
    };
    let body = |onym: &str, text: &str| {
        vec![
            Block::Open {
                kind: Container::Note {
                    onym: onym.into(),
                    family: NoteFamily::Footnote,
                    margin: false,
                },
                lemma: None,
            },
            Block::Paragraph { text: text.into() },
            Block::Close { hypograph: None },
        ]
    };
    let mut blocks = vec![
        Block::Paragraph {
            text: "“Behold, I send my messenger before your face,".into(),
        },
        callout("a", "“Behold,"),
        // an item that leads with its lemma reads `lemma: text`, and
        // its tokens are counted in that prose
        Block::Open {
            kind: Container::UnorderedList,
            lemma: None,
        },
        Block::Open {
            kind: Container::Item,
            lemma: Some("Исход".into()),
        },
        Block::Text {
            text: "эму победили".into(),
        },
        callout("b", "эму"),
        Block::Close { hypograph: None },
        Block::Close { hypograph: None },
    ];
    blocks.extend(body("a", "Malachi 3:1"));
    blocks.extend(body("b", "Так писали газеты."));
    let mut m = TextModel::build(blocks);
    m.tokenize();
    // the callout is the edge from the token it follows to its note,
    // and its `at` is that token's end
    assert_eq!(
        values(&m, "//*<noteref>->footnote | %(::onym; at = $-::at)"),
        [r#"%(onym = "a"; at = 8)"#, r#"%(onym = "b"; at = 10)"#]
    );
    assert_eq!(
        values(&m, "//*<noteref> | %(w = ::; end = :::end)"),
        [r#"%(w = ","; end = 8)"#, r#"%(w = "эму"; end = 10)"#]
    );
    // the token that ends where the callout stands
    assert_eq!(
        values(
            &m,
            "/paragraph[1]//token[:::end = 8] | %(w = ::; at = :::at)"
        ),
        [r#"%(w = ","; at = 7)"#]
    );
    assert_eq!(values(&m, "/paragraph[1]:: | substr(..8)"), ["“Behold,"]);
    assert_eq!(values(&m, "//unordered-item::"), ["Исход: эму победили"]);
    assert_eq!(
        values(&m, "//unordered-item//token[:::end = 10]::"),
        ["эму"]
    );
    assert_eq!(
        values(&m, "//unordered-item:: | substr(..10)"),
        ["Исход: эму"]
    );
    // what the offset is for: the word a callout follows, and the
    // prose before it, the offset handed to `substr` as it is read
    assert_eq!(
        values(
            &m,
            "//*<noteref> | .e(:::end) | /../..//token<word>[:::end <= $.e][-1]::"
        ),
        ["Behold", "эму"]
    );
    assert_eq!(
        values(
            &m,
            "//*<noteref> | .t(/../..::) | ->footnote | .at($-::at) | $.t | substr(..($.at))"
        ),
        ["“Behold,", "Исход: эму"]
    );
}

/// A producer reports a callout's place in the text it hands over,
/// as it hands it: the lowering folds the text's white space and
/// moves the place with it, and a chunk appended to a container's
/// text carries its place to where the chunk landed. A callout in a
/// table cell is the cell's, by the cell's row and place; row 0 is
/// the table itself.
#[test]
fn a_callouts_place_follows_the_text_as_it_is_folded() {
    use quarb_text::{Cell, NoteFamily, normalized_offset, trimmed_offset};
    // white space between two words is one space, and the place is
    // after it; leading and trailing white space is nothing
    assert_eq!(normalized_offset("a  b", 1), 1);
    assert_eq!(normalized_offset("a  b", 2), 2);
    assert_eq!(normalized_offset("a  b", 3), 2);
    assert_eq!(normalized_offset("a  b", 4), 3);
    assert_eq!(normalized_offset("  a\n\n b  ", 2), 0);
    assert_eq!(normalized_offset("  a\n\n b  ", 8), 3);
    assert_eq!(normalized_offset("  a\n\n b  ", 99), 3);
    // (inside a character: the place before it)
    assert_eq!(normalized_offset("ἦν", 1), 0);
    assert_eq!(trimmed_offset("  ab  ", 3), 1);
    assert_eq!(trimmed_offset("  ab  ", 1), 0);
    assert_eq!(trimmed_offset("  ab  ", 6), 2);

    let callout = |onym: &str, at: usize| Block::NoteRef {
        onym: onym.into(),
        family: Some(NoteFamily::Footnote),
        margin: false,
        at: Some(at as u32),
    };
    let body = |onym: &str| {
        vec![
            Block::Open {
                kind: Container::Note {
                    onym: onym.into(),
                    family: NoteFamily::Footnote,
                    margin: false,
                },
                lemma: None,
            },
            Block::Paragraph {
                text: format!("Note {onym}."),
            },
            Block::Close { hypograph: None },
        ]
    };
    let mut blocks = vec![
        Block::Paragraph {
            text: "  Ἐν ἀρχῇ \n ἦν ὁ λόγος. ".into(),
        },
        callout("a", "  Ἐν ἀρχῇ \n ἦν".len()),
        Block::Open {
            kind: Container::UnorderedList,
            lemma: None,
        },
        Block::Open {
            kind: Container::Item,
            lemma: None,
        },
        // two chunks of one item: the second starts after the first
        Block::Text {
            text: "Мой  дядя".into(),
        },
        callout("b", "Мой".len()),
        Block::Text {
            text: " самых  честных правил".into(),
        },
        callout("c", " самых  честных".len()),
        Block::Close { hypograph: None },
        Block::Close { hypograph: None },
        Block::Table {
            lemma: None,
            headers: Some(vec!["work".into(), "lines".into()]),
            rows: vec![
                vec![
                    Cell {
                        label: None,
                        text: "Илиада".into(),
                        ..Default::default()
                    },
                    Cell {
                        label: None,
                        text: "15693".into(),
                        ..Default::default()
                    },
                ],
                vec![
                    Cell {
                        label: None,
                        text: "Одиссея".into(),
                        ..Default::default()
                    },
                    Cell {
                        label: None,
                        text: "12  109".into(),
                        ..Default::default()
                    },
                ],
            ],
        },
        Block::AtCell { row: 0, cell: 0 },
        Block::NoteRef {
            onym: "t".into(),
            family: Some(NoteFamily::Footnote),
            margin: false,
            at: None,
        },
        Block::AtCell { row: 2, cell: 2 },
        callout("d", "12  109".len()),
    ];
    for onym in ["a", "b", "c", "d", "t"] {
        blocks.extend(body(onym));
    }
    let m = TextModel::build(blocks);
    assert_eq!(
        values(
            &m,
            "//*<noteref> | .b(:name) | ->footnote | %(::onym; at = $-::at; block = $.b)"
        ),
        [
            r#"%(onym = "a"; at = 10; block = "paragraph")"#,
            r#"%(onym = "b"; at = 3; block = "unordered-item")"#,
            r#"%(onym = "c"; at = 22; block = "unordered-item")"#,
            r#"%(onym = "t"; at = null; block = "ordered-list")"#,
            r#"%(onym = "d"; at = 13; block = "unordered-item")"#,
        ]
    );
    assert_eq!(
        values(
            &m,
            "//*<noteref> | .t(::) | ->footnote | .at($-::at) | [$.at != null] | $.t | substr(..($.at))"
        ),
        [
            "Ἐν ἀρχῇ ἦν",
            "Мой",
            "Мой дядя самых честных",
            "lines: 12 109"
        ]
    );
}

/// A callout is no node: it is the edge that leads to its note
/// (the user's rulings of 2026-11-27: "Agreed, one rule for verse and
/// prose"; "Agreed, token under lit: and corpus:, block otherwise.
/// keep onym."; of a callout that opens its block, "Agreed, option
/// 1", the block's first token; and "aside will have <asideref>. So
/// we can preserve <deixis> as the umbrella for <noteref> and
/// <asideref>"). The edge is named by the family, carries the
/// callout's place as `at`, and a note cited twice is reached by two
/// edges. The node an edge leaves wears `<noteref>` or `<asideref>`,
/// `<deixis>` and `<ref>`. A callout whose body is missing is no node
/// and no edge: its place wears those traits with `undef-` before
/// each ("simply prefix with undef-").
#[test]
fn a_callout_is_the_edge_to_its_note() {
    use quarb_text::NoteFamily;
    let build = || {
        let callout = |onym: &str, family, before: &str| Block::NoteRef {
            onym: onym.into(),
            family: Some(family),
            margin: false,
            at: Some(before.len() as u32),
        };
        let body = |onym: &str, family, text: &str| {
            vec![
                Block::Open {
                    kind: Container::Note {
                        onym: onym.into(),
                        family,
                        margin: false,
                    },
                    lemma: None,
                },
                Block::Paragraph { text: text.into() },
                Block::Close { hypograph: None },
            ]
        };
        let f = NoteFamily::Footnote;
        let mut blocks = vec![
            Block::Paragraph {
                text: "“Behold, I send my messenger before your face,".into(),
            },
            callout("a", f, "“Behold,"),
            callout("a", f, "“Behold, I send"),
            callout("z", f, ""),
            callout("m", NoteFamily::Aside, "“Behold, I"),
            callout("gone", f, "“Behold, I send my"),
            Block::Paragraph {
                text: "A second paragraph.".into(),
            },
        ];
        blocks.extend(body("a", f, "Malachi 3:1"));
        blocks.extend(body("z", f, "It opens the block."));
        blocks.extend(body("m", NoteFamily::Aside, "In the margin."));
        TextModel::build(blocks)
    };
    const EDGES: &str = "//*<deixis>->* | %(k = :name; ::onym; at = $-::at; label = $-:label)";

    // under a reading with no tokens the edge leaves the block
    let m = build();
    assert_eq!(values(&m, "*//footnote<note> @| count"), ["2"]);
    assert_eq!(values(&m, "//*<noteref> | :name"), ["paragraph"]);
    assert_eq!(values(&m, "//*<asideref> | :name"), ["paragraph"]);
    assert_eq!(values(&m, "//*<ref> | :name"), ["paragraph"]);
    assert_eq!(
        values(&m, EDGES),
        [
            r#"%(k = "footnote"; onym = "a"; at = 8; label = "footnote")"#,
            r#"%(k = "footnote"; onym = "a"; at = 15; label = "footnote")"#,
            r#"%(k = "footnote"; onym = "z"; at = 0; label = "footnote")"#,
            r#"%(k = "aside"; onym = "m"; at = 10; label = "aside")"#,
        ]
    );
    assert_eq!(
        values(&m, "/paragraph[1]->footnote::"),
        ["Malachi 3:1", "Malachi 3:1", "It opens the block."]
    );
    // the reverse walk answers everything that cites the note, an
    // edge from each place
    assert_eq!(
        values(
            &m,
            r#"*//footnote[::onym = "a"]<-footnote | %(from = :name; at = $-::at)"#
        ),
        [
            r#"%(from = "paragraph"; at = 8)"#,
            r#"%(from = "paragraph"; at = 15)"#
        ]
    );
    assert_eq!(values(&m, "//aside<-aside | :name"), ["paragraph"]);
    // the one with no body: no node and no edge; its place wears
    // the same traits with `undef-` before each, beside the plain
    // ones the good callouts give the paragraph
    assert_eq!(
        values(&m, "//*<undef-noteref> | %(k = :name; t = ::)"),
        [r#"%(k = "paragraph"; t = "“Behold, I send my messenger before your face,")"#]
    );
    assert_eq!(values(&m, "//*<undef-deixis> @| count"), ["1"]);
    assert_eq!(values(&m, "//*<undef-ref> @| count"), ["1"]);
    assert_eq!(values(&m, "//*<undef-asideref> @| count"), ["0"]);
    assert_eq!(values(&m, "/paragraph[1]/* @| count"), ["0"]);
    assert_eq!(values(&m, "*//footnote @| count"), ["2"]);
    assert_eq!(values(&m, "//paragraph<deixis> @| count"), ["1"]);

    // under one that holds tokens it leaves the token the callout
    // follows, and the first where the callout opens the block
    let mut m = build();
    m.tokenize();
    assert_eq!(
        values(&m, "//*<noteref> | %(k = :name; w = ::; end = :::end)"),
        [
            r#"%(k = "token"; w = "“"; end = 1)"#,
            r#"%(k = "token"; w = ","; end = 8)"#,
            r#"%(k = "token"; w = "send"; end = 15)"#,
        ]
    );
    assert_eq!(values(&m, "//*<asideref>::"), ["I"]);
    // (and the one that reaches no body marks the token it follows)
    assert_eq!(
        values(&m, "//*<undef-noteref> | %(k = :name; w = ::)"),
        [r#"%(k = "token"; w = "my")"#]
    );
    assert_eq!(values(&m, "//token<undef-ref>->* @| count"), ["0"]);
    assert_eq!(
        values(&m, EDGES),
        [
            r#"%(k = "footnote"; onym = "z"; at = 0; label = "footnote")"#,
            r#"%(k = "footnote"; onym = "a"; at = 8; label = "footnote")"#,
            r#"%(k = "aside"; onym = "m"; at = 10; label = "aside")"#,
            r#"%(k = "footnote"; onym = "a"; at = 15; label = "footnote")"#,
        ]
    );
    assert_eq!(values(&m, "/paragraph[1]->footnote @| count"), ["0"]);
    assert_eq!(
        values(&m, r#"*//footnote[::onym = "a"]<-footnote::"#),
        [",", "send"]
    );
    assert_eq!(values(&m, "//token<ref> @| count"), ["4"]);
    // a note stands outside the tree, and its tokens outside the
    // document's order: counted from one inside each note
    assert_eq!(
        values(&m, "*//footnote<note>//token[1] | %(w = ::; n = :::n)"),
        [r#"%(w = "Malachi"; n = 1)"#, r#"%(w = "It"; n = 1)"#]
    );
}

/// Under the corpus reading every word of the prose is a token once.
/// A quotation whose text stands in it directly (a quote paragraph
/// of a word processor, a LaTeX `quote`) is a block for that text: it
/// was no block of any kind, and its words had no tokens. A quotation
/// of paragraphs is none, its paragraphs being the blocks; the
/// attribution is no token either way.
#[test]
fn a_quotations_own_text_is_tokenized() {
    let mut m = TextModel::build(vec![
        Block::Open {
            kind: Container::Blockquote,
            lemma: None,
        },
        Block::Text {
            text: "Some say an army of horsemen is the fairest thing.".into(),
        },
        Block::Close {
            hypograph: Some("Sappho".into()),
        },
        Block::Open {
            kind: Container::Blockquote,
            lemma: None,
        },
        Block::Paragraph {
            text: "I say it is what one loves.".into(),
        },
        Block::Close { hypograph: None },
    ]);
    m.tokenize();
    assert_eq!(
        values(&m, "/blockquote[1]//token::"),
        [
            "Some", "say", "an", "army", "of", "horsemen", "is", "the", "fairest", "thing", "."
        ]
    );
    assert_eq!(values(&m, "/blockquote[1]/sentence @| count"), ["1"]);
    assert_eq!(
        values(&m, "/blockquote[1]::"),
        ["Some say an army of horsemen is the fairest thing.\nSappho"]
    );
    // (the second's words are its paragraph's)
    assert_eq!(values(&m, "/blockquote[2]/sentence @| count"), ["0"]);
    assert_eq!(
        values(&m, "/blockquote[2]/paragraph//token @| count"),
        ["8"]
    );
    assert_eq!(values(&m, "//token @| count"), ["19"]);
    assert_eq!(values(&m, r#"//token[:: = "Sappho"] @| count"#), ["0"]);
}

/// A note stands outside the tree (the user's ruling of 2026-11-27:
/// "the fact that //* does not reach notes is the whole point - //*
/// is the actual text, and notes sit outside of it. They are
/// reachable via the *// operator or ... //*<noteref>-><note>"; and
/// "the note is outside of the tree, so its tokens live outside of
/// the ordering"). A footnote's and an endnote's body is a non-tree
/// node: no child of the document, no parent, no path; its callout's
/// edge reaches it, and the universal search, which reaches a note
/// that nothing cites as well. What it holds is outside the tree
/// with it. An aside's body stays in the tree.
#[test]
fn a_note_stands_outside_the_tree() {
    use quarb_text::NoteFamily;
    let build = || {
        let body = |onym: &str, family, text: &str| {
            vec![
                Block::Open {
                    kind: Container::Note {
                        onym: onym.into(),
                        family,
                        margin: false,
                    },
                    lemma: None,
                },
                Block::Paragraph { text: text.into() },
                Block::Close { hypograph: None },
            ]
        };
        let callout = |onym: &str, family, before: &str| Block::NoteRef {
            onym: onym.into(),
            family: Some(family),
            margin: false,
            at: Some(before.len() as u32),
        };
        let mut blocks = vec![
            Block::Paragraph {
                text: "Sing, goddess, the wrath of Achilles.".into(),
            },
            callout("a", NoteFamily::Footnote, "Sing, goddess"),
            callout("e", NoteFamily::Endnote, "Sing, goddess, the wrath"),
            callout("m", NoteFamily::Aside, "Sing"),
            Block::Paragraph {
                text: "Many souls it sent to Hades.".into(),
            },
        ];
        blocks.extend(body("a", NoteFamily::Footnote, "The Muse is meant."));
        blocks.extend(body("e", NoteFamily::Endnote, "Its cause is told later."));
        blocks.extend(body("m", NoteFamily::Aside, "Book one."));
        // a note that nothing cites: dropped (below)
        blocks.extend(body("lone", NoteFamily::Footnote, "Cited by nothing."));
        TextModel::build(blocks)
    };
    let m = build();
    // the text: the notes and what they hold are no part of it
    assert_eq!(values(&m, "//footnote @| count"), ["0"]);
    assert_eq!(values(&m, "//*<note> @| count"), ["0"]);
    assert_eq!(
        values(&m, "//paragraph::"),
        [
            "Sing, goddess, the wrath of Achilles.",
            "Many souls it sent to Hades.",
            "Book one."
        ]
    );
    assert_eq!(
        values(&m, "^::"),
        ["Sing, goddess, the wrath of Achilles.\nMany souls it sent to Hades.\nBook one."]
    );
    assert_eq!(
        values(&m, "/* | :name"),
        ["paragraph", "paragraph", "aside"]
    );
    // reached by the callout's edge (the paragraph's three: its
    // notes', and its aside's, which is in the tree)…
    assert_eq!(
        values(
            &m,
            "//*<noteref>->* | %(k = :name; t = ::; out = :is-non-tree)"
        ),
        [
            r#"%(k = "footnote"; t = "The Muse is meant."; out = true)"#,
            r#"%(k = "endnote"; t = "Its cause is told later."; out = true)"#,
            r#"%(k = "aside"; t = "Book one."; out = false)"#,
        ]
    );
    assert_eq!(
        values(&m, "//*<noteref>->footnote/paragraph::"),
        ["The Muse is meant."]
    );
    // …and by the universal search. The note that nothing cites is
    // no part of the arbor (the user's ruling of 2026-11-27: "no need
    // to keep it, drop unconnected notes unless mounted"; it was
    // listed here, joined by no edge, on pin 43).
    assert_eq!(
        values(
            &m,
            "*//*<note> | %(k = :name; ::onym; cited = (<-* @| count))"
        ),
        [
            r#"%(k = "footnote"; onym = "a"; cited = 1)"#,
            r#"%(k = "endnote"; onym = "e"; cited = 1)"#,
        ]
    );
    assert_eq!(values(&m, "*//paragraph @| count"), ["5"]);
    assert_eq!(values(&m, r#"*//paragraph[:: *= "Cited"] @| count"#), ["0"]);
    // a non-tree node: named and numbered as any node, with no
    // place under the root; what it holds is outside with it
    assert_eq!(
        values(
            &m,
            r#"*//footnote[::onym = "a"] | %(:name; :is-non-tree; :is-root; :depth; :index; p = :name-path)"#
        ),
        [
            r#"%(name = "footnote"; is-non-tree = true; is-root = false; depth = null; index = null; p = null)"#
        ]
    );
    assert_eq!(
        values(
            &m,
            r#"*//footnote[::onym = "a"]/paragraph | %(:is-non-tree; :parent-name; p = :name-path)"#
        ),
        [r#"%(is-non-tree = true; parent-name = "footnote"; p = null)"#]
    );
    assert_eq!(values(&m, "//aside | :is-non-tree"), ["false"]);

    // with tokens: the text's count runs without the notes, and each
    // note's from one inside it
    let mut m = build();
    m.tokenize();
    // (nine and seven in the two paragraphs, three in the aside,
    // which follows the block that holds its anchor)
    assert_eq!(values(&m, "//token @| count"), ["19"]);
    assert_eq!(values(&m, r#"//token[:: = "Muse"] @| count"#), ["0"]);
    assert_eq!(values(&m, r#"*//token[:: = "Muse"] @| count"#), ["1"]);
    assert_eq!(
        values(&m, "//paragraph[2]//token[1] | %(w = ::; n = :::n)"),
        [r#"%(w = "Many"; n = 13)"#]
    );
    assert_eq!(
        values(
            &m,
            "*//*<note>//token[1] | %(w = ::; n = :::n; s = :::sentence)"
        ),
        [
            r#"%(w = "The"; n = 1; s = 1)"#,
            r#"%(w = "Its"; n = 1; s = 1)"#,
        ]
    );
    assert_eq!(values(&m, r#"*//token[:: = "Cited"] @| count"#), ["0"]);
    assert_eq!(
        values(&m, "//token<noteref>->footnote//token<word>::"),
        ["The", "Muse", "is", "meant"]
    );
}

/// A note that nothing connects to the text is dropped (the user's
/// ruling of 2026-11-27: "no need to keep it, drop unconnected notes
/// unless mounted"). Kept: a note a callout in the text cites; a note
/// cited from a kept note; a note a reference in the text lands on.
/// Dropped with what it holds: a note nothing cites, and a note cited
/// only from inside a dropped one. Mounted, every note stands in the
/// tree.
#[test]
fn a_note_nothing_connects_to_the_text_is_dropped() {
    use quarb_text::NoteFamily;
    let build = || {
        let open = |onym: &str| Block::Open {
            kind: Container::Note {
                onym: onym.into(),
                family: NoteFamily::Footnote,
                margin: false,
            },
            lemma: None,
        };
        let callout = |onym: &str, before: &str| Block::NoteRef {
            onym: onym.into(),
            family: Some(NoteFamily::Footnote),
            margin: false,
            at: Some(before.len() as u32),
        };
        let paragraph = |text: &str| Block::Paragraph { text: text.into() };
        let close = || Block::Close { hypograph: None };
        TextModel::build(vec![
            paragraph("Sing, goddess, the wrath of Achilles."),
            callout("cited", "Sing, goddess"),
            paragraph("See the last note."),
            Block::Ref {
                target: "here".into(),
                text: Some("the last note".into()),
                internal: true,
                at: None,
            },
            // cited from the text, and citing another
            open("cited"),
            paragraph("The Muse is meant."),
            callout("inner", "The Muse"),
            close(),
            // cited from a kept note
            open("inner"),
            paragraph("Calliope, by her office."),
            close(),
            // cited by nothing, and citing another
            open("lone"),
            paragraph("Cited by nothing."),
            callout("orphan", "Cited"),
            close(),
            // cited only from the dropped one
            open("orphan"),
            paragraph("Reached from nowhere."),
            close(),
            // no callout, but a reference in the text lands on it
            open("landed"),
            paragraph("A reference lands here."),
            Block::Anchor {
                onym: "here".into(),
            },
            close(),
        ])
    };
    let m = build();
    assert_eq!(
        values(&m, "*//footnote::onym"),
        ["cited", "inner", "landed"]
    );
    assert_eq!(
        values(&m, "*//paragraph::"),
        [
            "Sing, goddess, the wrath of Achilles.",
            "See the last note.",
            "The Muse is meant.",
            "Calliope, by her office.",
            "A reference lands here.",
        ]
    );
    // the edges that keep them: the callout, the callout inside the
    // note it reaches, the reference
    assert_eq!(
        values(
            &m,
            "//*<noteref>->footnote | %(::onym; then = (//*<noteref>->footnote::onym))"
        ),
        [r#"%(onym = "cited"; then = "inner")"#]
    );
    assert_eq!(
        values(&m, "//ref | %(::target; to = (->ref | :name))"),
        [r#"%(target = "here"; to = "anchor")"#]
    );
    // a dropped note's words are no tokens
    let mut m = build();
    m.tokenize();
    assert_eq!(
        values(&m, "*//footnote | (//token<word> @| count)"),
        ["4", "4", "4"]
    );
    assert_eq!(values(&m, r#"*//token[:: = "nowhere"] @| count"#), ["0"]);
    // mounted, every note stands in the tree, and the ones no callout
    // cites are found there (the second is the one a reference lands
    // in; `orphan` is cited from `lone`, which stands in the tree now)
    let mut m = build();
    m.mount_notes();
    assert_eq!(
        values(&m, "/footnotes/footnote::onym"),
        ["cited", "inner", "lone", "orphan", "landed"]
    );
    assert_eq!(
        values(&m, "//footnote[!<-footnote]::onym"),
        ["lone", "landed"]
    );
}

/// `?notes=mounted` (the user's words of 2026-11-27: "?notes=mounted
/// and ?notes=hidden (for mounted but hidden tokens as we have it now
/// with ?notes=omit)", the first mounting them "at /footnotes,
/// /endnotes etc."): each family's notes in the tree under a node of
/// their own at the root, their tokens counted after the text's.
#[test]
fn notes_mount_in_the_tree_under_their_family() {
    use quarb_text::NoteFamily;
    let build = || {
        let body = |onym: &str, family, text: &str| {
            vec![
                Block::Open {
                    kind: Container::Note {
                        onym: onym.into(),
                        family,
                        margin: false,
                    },
                    lemma: None,
                },
                Block::Paragraph { text: text.into() },
                Block::Close { hypograph: None },
            ]
        };
        let callout = |onym: &str, family, before: &str| Block::NoteRef {
            onym: onym.into(),
            family: Some(family),
            margin: false,
            at: Some(before.len() as u32),
        };
        let mut blocks = vec![
            Block::Paragraph {
                text: "Sing, goddess, the wrath of Achilles.".into(),
            },
            callout("a", NoteFamily::Footnote, "Sing, goddess"),
            callout("e", NoteFamily::Endnote, "Sing, goddess, the wrath"),
            callout("m", NoteFamily::Aside, "Sing"),
            Block::Paragraph {
                text: "Many souls it sent to Hades.".into(),
            },
        ];
        // (the endnote's body is met before the second footnote's:
        // the tree holds each family together)
        blocks.extend(body("a", NoteFamily::Footnote, "The Muse is meant."));
        blocks.extend(body("e", NoteFamily::Endnote, "Its cause is told later."));
        blocks.extend(body("m", NoteFamily::Aside, "Book one."));
        blocks.extend(body("lone", NoteFamily::Footnote, "Cited by nothing."));
        TextModel::build(blocks)
    };
    let mut m = build();
    m.mount_notes();
    assert_eq!(
        values(&m, "/* | :name"),
        ["paragraph", "paragraph", "aside", "footnotes", "endnotes"]
    );
    assert_eq!(values(&m, "/footnotes/footnote::onym"), ["a", "lone"]);
    assert_eq!(values(&m, "/endnotes/endnote::onym"), ["e"]);
    assert_eq!(
        values(
            &m,
            "//*<note> | %(k = :name; ::onym; out = :is-non-tree; :depth; p = :name-path)"
        ),
        [
            r#"%(k = "footnote"; onym = "a"; out = false; depth = 2; p = "/footnotes/footnote")"#,
            r#"%(k = "footnote"; onym = "lone"; out = false; depth = 2; p = "/footnotes/footnote")"#,
            r#"%(k = "endnote"; onym = "e"; out = false; depth = 2; p = "/endnotes/endnote")"#,
        ]
    );
    // the universal search meets each once
    assert_eq!(values(&m, "*//*<note> @| count"), ["3"]);
    assert_eq!(values(&m, "*//paragraph @| count"), ["6"]);
    assert_eq!(values(&m, "//paragraph @| count"), ["6"]);
    // the callout's edge reaches the note where it stands
    assert_eq!(
        values(&m, "//*<noteref>->footnote | %(t = ::; up = :parent-name)"),
        [r#"%(t = "The Muse is meant."; up = "footnotes")"#]
    );
    // the document's prose holds the notes' after the text's
    assert_eq!(
        values(&m, "/footnotes::"),
        ["The Muse is meant.\nCited by nothing."]
    );
    assert_eq!(
        values(&m, "^::"),
        [
            "Sing, goddess, the wrath of Achilles.\nMany souls it sent to Hades.\nBook one.\n\
          The Muse is meant.\nCited by nothing.\nIts cause is told later."
        ]
    );

    // with tokens: the notes' are counted after the text's, as the
    // tree holds them
    m.tokenize();
    assert_eq!(values(&m, "//token @| count"), ["34"]);
    assert_eq!(values(&m, "*//token @| count"), ["34"]);
    assert_eq!(
        values(
            &m,
            "//*<note>//token[1] | %(w = ::; n = :::n; s = :::sentence)"
        ),
        [
            r#"%(w = "The"; n = 20; s = 4)"#,
            r#"%(w = "Cited"; n = 25; s = 5)"#,
            r#"%(w = "Its"; n = 29; s = 6)"#,
        ]
    );
    // one count with the text's, the notes' in the tree's order (the
    // lone footnote before the endnote, which was met first)
    assert_eq!(
        values(&m, "//*<note>//token | :::n"),
        (20..=34).map(|n| n.to_string()).collect::<Vec<_>>()
    );

    // hidden: the same tree, and the notes hold no tokens
    let mut m = build();
    m.mount_notes();
    m.omit_notes(true);
    m.tokenize();
    assert_eq!(values(&m, "/footnotes/footnote::onym"), ["a", "lone"]);
    assert_eq!(values(&m, "//token @| count"), ["16"]);
    assert_eq!(values(&m, "//*<note>//token @| count"), ["0"]);

    // a document with no endnote gets no node for them, and one with
    // no note none at all
    let mut m = TextModel::build(vec![Block::Paragraph {
        text: "Sing, goddess.".into(),
    }]);
    m.mount_notes();
    assert_eq!(values(&m, "/* | :name"), ["paragraph"]);
}

/// A milestone stands outside the tree and points to the text (the
/// user's rulings of 2026-11-27: "milestones would be living outside
/// of the tree ... and pointing to the text"; "use scheme's own name,
/// or just "milestone" if not provided"; "next block's first token").
/// With several schemes in a document `::milestone` is the one in
/// force under the scheme the mount picks, the first met where it
/// picks none, and `::milestones` the record of them all ("Let's use
/// ::milestone when a single scheme is present, and a record
/// ::milestones for several").
#[test]
fn milestones_stand_outside_the_tree_and_point_to_the_text() {
    let build = || {
        let first = "Sing, goddess, the wrath of Achilles.";
        let milestone = |scheme: &str, value: &str, before: &str| Block::Milestone {
            scheme: scheme.into(),
            value: value.into(),
            at: before.len() as u32,
            genoses: Vec::new(),
        };
        TextModel::build(vec![
            Block::Heading {
                level: 1,
                lemma: "Book One".into(),
            },
            Block::Paragraph { text: first.into() },
            milestone("line", "1.1", ""),
            milestone("page", "p3", "Sing, goddess, "),
            // one that names no scheme, and one that closes its block
            milestone("", "mark", "Sing, "),
            milestone("line", "1.2", first),
            Block::Paragraph {
                text: "Many souls it sent to Hades.".into(),
            },
            milestone("page", "p4", "Many souls "),
        ])
    };
    // every milestone of every scheme, a scheme after another in the
    // order the schemes are first met
    const EDGES: &str =
        "*//*<milestone> | %(::scheme; ::value; to = (->milestone | :name); t = (->milestone::))";
    // no token: the block each stands in, the next for the one that
    // closes its block
    let m = build();
    assert_eq!(values(&m, "//*<milestone> @| count"), ["0"]);
    assert_eq!(
        values(&m, EDGES),
        [
            r#"%(scheme = "line"; value = "1.1"; to = "paragraph"; t = "Sing, goddess, the wrath of Achilles.")"#,
            r#"%(scheme = "line"; value = "1.2"; to = "paragraph"; t = "Many souls it sent to Hades.")"#,
            r#"%(scheme = "page"; value = "p3"; to = "paragraph"; t = "Sing, goddess, the wrath of Achilles.")"#,
            r#"%(scheme = "page"; value = "p4"; to = "paragraph"; t = "Many souls it sent to Hades.")"#,
            r#"%(scheme = "milestone"; value = "mark"; to = "paragraph"; t = "Sing, goddess, the wrath of Achilles.")"#,
        ]
    );
    // A scheme is a node outside the tree, named as the scheme, of
    // the kind `scheme`; the scheme of a source that names none is
    // `milestone` ("use scheme's own name, or just "milestone" if not
    // provided").
    assert_eq!(
        values(
            &m,
            "*//*<scheme> | %(:name; :kind; n = (/* @| count); out = :is-non-tree)"
        ),
        [
            r#"%(name = "line"; kind = "scheme"; n = 2; out = true)"#,
            r#"%(name = "page"; kind = "scheme"; n = 2; out = true)"#,
            r#"%(name = "milestone"; kind = "scheme"; n = 1; out = true)"#,
        ]
    );
    assert_eq!(values(&m, "//*<scheme> @| count"), ["0"]);
    // (it is no block of the text, and reads no milestone itself)
    assert_eq!(
        values(&m, "*//page | %(t = :traits; ::milestone; ::cite)"),
        [r#"%(t = @("scheme"); milestone = null; cite = null)"#]
    );
    // its children are its milestones in the order of the text, each
    // named by its value
    assert_eq!(values(&m, "*//line/* | :name"), ["1.1", "1.2"]);
    assert_eq!(values(&m, "*//page/*::value"), ["p3", "p4"]);
    assert_eq!(values(&m, "*//milestone/*::value"), ["mark"]);
    assert_eq!(
        values(
            &m,
            "*//page/p4 | %(:name; :kind; ::scheme; up = :parent-name; to = (->milestone::))"
        ),
        [
            r#"%(name = "p4"; kind = "milestone"; scheme = "page"; up = "page"; to = "Many souls it sent to Hades.")"#
        ]
    );
    // a value that is no plain name stands in quotes
    assert_eq!(values(&m, r#"*//line/"1.2"::value"#), ["1.2"]);
    // each wears its scheme as a trait after its kind ("please make
    // sure each *//milestone carries its scheme as a trait"); where
    // the scheme is `milestone` the two are one word
    assert_eq!(values(&m, "*//*<line>::value"), ["1.1", "1.2"]);
    assert_eq!(
        values(
            &m,
            r#"*//*<milestone>[::value = "p3" || ::value = "mark"] | %(::scheme; t = :traits)"#
        ),
        [
            r#"%(scheme = "page"; t = @("milestone"; "page"))"#,
            r#"%(scheme = "milestone"; t = @("milestone"))"#,
        ]
    );
    // The edge is `milestone` under every scheme ("The edge always
    // named `milestone`, the scheme as the trait"): one scheme's by
    // the trait of the milestone it reaches.
    assert_eq!(
        values(
            &m,
            "//paragraph | %(named = (<-milestone @| count); every = (<-* @| count))"
        ),
        ["%(named = 3; every = 3)", "%(named = 2; every = 2)"]
    );
    assert_eq!(
        values(
            &m,
            r#"//paragraph | %(lines = (<-milestone<line>::value @| join(" ")); pages = (<-milestone<page>::value @| join(" ")); bare = (<-milestone[::scheme = "milestone"]::value @| join(" ")); all = (<-milestone | :name @| join(" ")))"#
        ),
        [
            r#"%(lines = "1.1"; pages = "p3"; bare = "mark"; all = "1.1 p3 mark")"#,
            r#"%(lines = "1.2"; pages = "p4"; bare = ""; all = "1.2 p4")"#,
        ]
    );
    assert_eq!(values(&m, "//paragraph<-line @| count"), ["0"]);
    // a block reads the milestone in force where it starts (the
    // first scheme met is `line`), a container the first inside it
    assert_eq!(
        values(&m, "//paragraph | %(::milestone; ::milestones; ::cite)"),
        [
            r#"%(milestone = "1.1"; milestones = %(line = "1.1"; page = null; milestone = null); cite = @("Book One"))"#,
            r#"%(milestone = "1.2"; milestones = %(line = "1.2"; page = "p3"; milestone = "mark"); cite = @("Book One"))"#,
        ]
    );
    assert_eq!(
        values(&m, "//section | %(::milestone; ::milestones; ::cite)"),
        [
            r#"%(milestone = "1.1"; milestones = %(line = "1.1"; page = "p3"; milestone = "mark"); cite = @("Book One"))"#
        ]
    );
    // with tokens: the token at whose start each stands
    let mut m = build();
    m.tokenize();
    assert_eq!(
        values(
            &m,
            "*//*<milestone> | %(::value; to = (->milestone::); n = (->milestone:::n))"
        ),
        [
            r#"%(value = "1.1"; to = "Sing"; n = 3)"#,
            r#"%(value = "1.2"; to = "Many"; n = 12)"#,
            r#"%(value = "p3"; to = "the"; n = 7)"#,
            r#"%(value = "p4"; to = "it"; n = 14)"#,
            r#"%(value = "mark"; to = "goddess"; n = 5)"#,
        ]
    );
    // the heading's words stand before every milestone
    assert_eq!(
        values(
            &m,
            "//token<word> | %(w = ::; ::milestone; ::milestones) @| first(5)"
        ),
        [
            r#"%(w = "Book"; milestone = null; milestones = %(line = null; page = null; milestone = null))"#,
            r#"%(w = "One"; milestone = null; milestones = %(line = null; page = null; milestone = null))"#,
            r#"%(w = "Sing"; milestone = "1.1"; milestones = %(line = "1.1"; page = null; milestone = null))"#,
            r#"%(w = "goddess"; milestone = "1.1"; milestones = %(line = "1.1"; page = null; milestone = "mark"))"#,
            r#"%(w = "the"; milestone = "1.1"; milestones = %(line = "1.1"; page = "p3"; milestone = "mark"))"#,
        ]
    );
    assert_eq!(
        values(
            &m,
            r#"//token[:: = "souls"] | %(::milestone; p = ::milestones["page"]; ::cite)"#
        ),
        [r#"%(milestone = "1.2"; p = "p3"; cite = @("Book One"))"#]
    );
    assert_eq!(
        values(
            &m,
            r#"//token[:: = "Hades"] | %(::milestone; p = ::milestones["page"])"#
        ),
        [r#"%(milestone = "1.2"; p = "p4")"#]
    );
    // the scheme the mount picks
    let mut m = build();
    m.set_cite_scheme("page");
    m.tokenize();
    assert_eq!(
        values(&m, r#"//token<word>[::milestone = "p3"]::"#),
        ["the", "wrath", "of", "Achilles", "Many", "souls"]
    );
    assert_eq!(
        values(&m, r#"//token[:: = "Sing"] | %(::milestone; ::milestones)"#),
        [r#"%(milestone = null; milestones = %(line = "1.1"; page = null; milestone = null))"#]
    );
}

/// A milestone that stands right after a heading, in no block of its
/// own, closes the heading: its edge leads to the first word AFTER
/// the heading ("next block's first token"), and the heading's own
/// words do not read it. (It stood at the heading's start: the edge
/// led to the heading's first word, which answered the milestone as
/// its own. Lang's finding on pin 44, on a TEI text that opens
/// `<head>Apology</head><milestone unit="page" n="17"/><p>`: every
/// Perseus text opens so.)
#[test]
fn a_milestone_after_a_heading_leads_past_it() {
    let build = || {
        TextModel::build(vec![
            Block::Heading {
                level: 1,
                lemma: "Apology".into(),
            },
            // (a block with no prose of its own: the end of the flow
            // block before it)
            Block::Milestone {
                scheme: "page".into(),
                value: "17".into(),
                at: u32::MAX,
                genoses: Vec::new(),
            },
            Block::Paragraph {
                text: "How you, men of Athens, have been affected.".into(),
            },
            Block::Milestone {
                scheme: "page".into(),
                value: "18".into(),
                at: "How you, men of Athens, have been affected.".len() as u32,
                genoses: Vec::new(),
            },
            Block::Paragraph {
                text: "Hence I must defend myself.".into(),
            },
        ])
    };
    let m = build();
    assert_eq!(
        values(
            &m,
            "*//page/* | %(::value; to = (->milestone | :name); t = (->milestone::))"
        ),
        [
            r#"%(value = "17"; to = "paragraph"; t = "How you, men of Athens, have been affected.")"#,
            r#"%(value = "18"; to = "paragraph"; t = "Hence I must defend myself.")"#,
        ]
    );
    let mut m = build();
    m.tokenize();
    assert_eq!(
        values(
            &m,
            "*//page/* | %(::value; to = (->milestone::); n = (->milestone:::n))"
        ),
        [
            r#"%(value = "17"; to = "How"; n = 2)"#,
            r#"%(value = "18"; to = "Hence"; n = 13)"#,
        ]
    );
    assert_eq!(
        values(&m, "//token | %(w = ::; ::milestone) @| first(2)"),
        [
            r#"%(w = "Apology"; milestone = null)"#,
            r#"%(w = "How"; milestone = "17")"#,
        ]
    );
}

/// Ruling #35 as amended: resolution pairs (family, onym); a
/// callout whose source declares no family (an HTML noteref)
/// takes its resolved body's family, and dangles as a footnote.
#[test]
fn open_family_callouts_take_their_bodys_family() {
    use quarb_text::NoteFamily;
    let m = TextModel::build(vec![
        Block::Paragraph {
            text: "Prose.".into(),
        },
        Block::NoteRef {
            onym: "a".into(),
            family: None,
            margin: false,
            at: None,
        },
        Block::NoteRef {
            onym: "b".into(),
            family: None,
            margin: false,
            at: None,
        },
        Block::NoteRef {
            onym: "c".into(),
            family: None,
            margin: false,
            at: None,
        },
        Block::Open {
            kind: Container::Note {
                onym: "a".into(),
                family: NoteFamily::Footnote,
                margin: false,
            },
            lemma: None,
        },
        Block::Text {
            text: "The footnote.".into(),
        },
        Block::Close { hypograph: None },
        Block::Open {
            kind: Container::Note {
                onym: "b".into(),
                family: NoteFamily::Endnote,
                margin: false,
            },
            lemma: None,
        },
        Block::Text {
            text: "The endnote.".into(),
        },
        Block::Close { hypograph: None },
    ]);
    assert_eq!(values(&m, "//*<deixis>->footnote::"), ["The footnote."]);
    assert_eq!(values(&m, "//*<deixis>->endnote::"), ["The endnote."]);
    // the one that reaches no body: no node, and its place wears
    // the note's traits with `undef-` before them, a callout with
    // no declared family being a footnote's
    assert_eq!(values(&m, "//*<undef-noteref> | :name"), ["paragraph"]);
    assert_eq!(values(&m, "*//footnote @| count"), ["1"]);
    // the body IS the note: <note> marks the two bodies,
    // whichever family; <deixis> marks the place that cites them,
    // one paragraph for the two
    assert_eq!(values(&m, "*//*<note> @| count"), ["2"]);
    assert_eq!(values(&m, "//*<deixis> | :name"), ["paragraph"]);
    assert_eq!(values(&m, "//*<noteref>->* @| count"), ["2"]);
}

/// Ruling #36: marks are invisible anchors — no `<block>` trait,
/// no contribution to the surrounding prose — carrying `::term`
/// as written with `|...` directives stripped.
#[test]
fn index_marks_are_invisible_anchors() {
    let m = TextModel::build(vec![
        Block::Paragraph {
            text: "Emus advanced.".into(),
        },
        Block::IndexMark { term: "emu".into() },
        Block::IndexMark {
            term: "wheat districts|textbf".into(),
        },
    ]);
    assert_eq!(values(&m, "//index-mark::term"), ["emu", "wheat districts"]);
    assert_eq!(values(&m, "/paragraph::"), ["Emus advanced."]);
    assert_eq!(values(&m, "//*<block> @| count"), ["1"]);
}

/// Ruling #37: verse holds stanzas holding lines; the line's
/// taxis numbers lines continuously across stanzas (the
/// citation coordinate), and the flattened prose separates
/// stanzas with a blank line.
#[test]
fn verse_lines_carry_the_citation_coordinate() {
    let m = TextModel::build(vec![Block::Verse {
        lemma: Some("Ode".into()),
        strophes: vec![
            vec![
                "Happy the man, whose wish && care".into(),
                "A few paternal acres bound,".into(),
            ],
            vec![
                "Content to breathe his native air,".into(),
                "In his own ground.".into(),
            ],
        ],
        hypograph: None,
    }]);
    assert_eq!(values(&m, "//poetry::lemma"), ["Ode"]);
    assert_eq!(values(&m, "//stanza @| count"), ["2"]);
    assert_eq!(values(&m, "//line @| count"), ["4"]);
    // continuous numbering across stanzas
    assert_eq!(
        values(&m, r#"//line[::taxis = 3]::"#),
        ["Content to breathe his native air,"]
    );
    assert_eq!(values(&m, "//stanza[2]/line[1]::taxis"), ["3"]);
    // stanzas separate with a blank line in the flattened prose
    assert_eq!(
        values(&m, "//poetry::"),
        [
            "Ode\nHappy the man, whose wish && care\nA few paternal acres bound,\n\nContent to breathe his native air,\nIn his own ground."
        ]
    );
    // sub-block structure: only the poetry block carries <block>
    assert_eq!(values(&m, "//poetry<block> @| count"), ["1"]);
    assert_eq!(values(&m, "//line<block> @| count"), ["0"]);
}

/// The corpus reading (with its sentence tier): under every prose block its sentences, under each its
/// tokens — UAX #29 word segments with their class as a trait,
/// `::lower`, and document-wide `:::n` / `:::sentence`; the
/// block's own prose and the renderers are unchanged, and a
/// sibling step stops at the sentence.
#[test]
fn corpus_reading_tokenizes_prose_blocks() {
    let mut m = TextModel::parse_plain(
        "CHAPTER I\n\nTom’s aunt said: “Dr. Smith owes 3,000 dollars.” No answer.\n\nSecond one.",
    );
    m.tokenize();
    assert_eq!(values(&m, "//paragraph @| count"), ["3"]);
    assert_eq!(
        values(&m, "//paragraph[2]::"),
        ["Tom’s aunt said: “Dr. Smith owes 3,000 dollars.” No answer."]
    );
    // don’t-style apostrophes and 3,000 stay whole; punctuation is its own token.
    assert_eq!(
        values(&m, "//paragraph[2]//token::"),
        [
            "Tom’s", "aunt", "said", ":", "“", "Dr", ".", "Smith", "owes", "3,000", "dollars", ".",
            "”", "No", "answer", "."
        ]
    );
    // The sentence tier: the paragraph's sentences are its
    // children, the tokens theirs; a sentence answers its text and
    // its document-wide ordinal, is derived, and is no block.
    assert_eq!(values(&m, "//paragraph[2]/sentence @| count"), ["3"]);
    assert_eq!(values(&m, "//paragraph[2]/sentence[3]::"), ["No answer."]);
    assert_eq!(values(&m, "//paragraph[2]/sentence[3]:::n"), ["4"]);
    assert_eq!(
        values(&m, "//paragraph[2]/sentence[3]/token::"),
        ["No", "answer", "."]
    );
    assert_eq!(values(&m, "//sentence<derived> @| count"), ["5"]);
    assert_eq!(values(&m, "//sentence<block> @| count"), ["0"]);
    assert_eq!(values(&m, "//paragraph[2]/* @| count"), ["3"]);
    assert_eq!(
        values(&m, "//paragraph[2]/sentence[2]>sentence::"),
        ["No answer."]
    );
    assert_eq!(values(&m, "//token<word> @| count"), ["13"]);
    assert_eq!(values(&m, "//token<number>::"), ["3,000"]);
    assert_eq!(values(&m, "//token<punct> @| count"), ["7"]);
    assert_eq!(values(&m, "//token[:: = \"Tom’s\"]::lower"), ["tom’s"]);
    assert_eq!(values(&m, "//token[:: = \"Smith\"]::class"), ["word"]);
    // Positions count through the document; the heading's tokens come first.
    assert_eq!(values(&m, "//token[:: = \"Tom’s\"]:::n"), ["3"]);
    assert_eq!(values(&m, "//token[:: = \"Tom’s\"]::n"), ["3"]);
    // UAX #29 breaks after "Dr." — the sentence ordinal shows it,
    // and the sibling step stops there: the sentence
    // is the token's parent.
    assert_eq!(values(&m, "//token[:: = \"Dr\"]:::sentence"), ["2"]);
    assert_eq!(values(&m, "//token[:: = \"Smith\"]:::sentence"), ["3"]);
    assert_eq!(
        values(&m, "//token[:: = \"Dr\"]>token>token @| count"),
        ["0"]
    );
    assert_eq!(values(&m, "//token[:: = \"Dr\"]>token::"), ["."]);
    // `::sentence` is the sentence's text; `:::sentence` its ordinal.
    assert_eq!(
        values(&m, "//token[:: = \"Smith\"]::sentence"),
        ["Smith owes 3,000 dollars.”"]
    );
    assert_eq!(values(&m, "//token[:: = \"No\"]::sentence"), ["No answer."]);
    // Quotation marks wear <quote> beside <punct>.
    assert_eq!(values(&m, "//token<quote>::"), ["“", "”"]);
    assert_eq!(values(&m, "//token<quote><punct> @| count"), ["2"]);
    assert_eq!(values(&m, "//token<quote>::class"), ["punct", "punct"]);
    // A token is not a block; the paragraph still is.
    assert_eq!(values(&m, "//token<block> @| count"), ["0"]);
    assert_eq!(values(&m, "//paragraph<block> @| count"), ["3"]);
    // The renderers see prose, never tokens.
    let md = quarb::koine::render_node(
        &m,
        quarb::adapter::NodeId(0),
        quarb::koine::Render::Markdown,
    );
    assert!(!md.contains("Tom’s\n\naunt"), "{md}");
    assert!(md.contains("Tom’s aunt said"), "{md}");
}

/// Sentence bonds: a `.desm` abbreviation undoes a
/// UAX #29 break; the tokens and their positions are untouched,
/// only `:::sentence` and `::sentence` change.
#[test]
fn sentence_tailoring_undoes_declared_breaks() {
    let text = "Tom met Dr. Smith. He owed 3,000 dollars. so he said. Then Mrs. Polly came.";
    let mut plain = TextModel::parse_plain(text);
    plain.tokenize();
    assert_eq!(values(&plain, "//token[:: = \"Smith\"]:::sentence"), ["2"]);
    // UAX #29 itself keeps "dollars. so" together (no break before a
    // lowercase letter): five sentences before the tailoring.
    assert_eq!(
        values(&plain, "//token | .s(:::sentence) @|{.s} count @| count"),
        ["5"]
    );
    let tailoring = syndesmos::Syndesmos::parse("Dr.\nMrs.\n").unwrap();
    let mut tailored = TextModel::parse_plain(text);
    tailored.tokenize_with(Some(&tailoring));
    assert_eq!(
        values(&tailored, "//token[:: = \"Smith\"]:::sentence"),
        ["1"]
    );
    assert_eq!(
        values(&tailored, "//token[:: = \"Smith\"]::sentence"),
        ["Tom met Dr. Smith."]
    );
    // "so he said." joins the sentence before it; "Then Mrs. Polly came." is one.
    assert_eq!(
        values(&tailored, "//token[:: = \"so\"]::sentence"),
        ["He owed 3,000 dollars. so he said."]
    );
    assert_eq!(
        values(&tailored, "//token[:: = \"Polly\"]:::sentence"),
        ["3"]
    );
    assert_eq!(
        values(&tailored, "//token | .s(:::sentence) @|{.s} count @| count"),
        ["3"]
    );
    // Same tokens, same positions.
    assert_eq!(
        values(&tailored, "//token @| count"),
        values(&plain, "//token @| count")
    );
    assert_eq!(
        values(&tailored, "//token[:: = \"Polly\"]:::n"),
        values(&plain, "//token[:: = \"Polly\"]:::n")
    );
    // An abbreviation is a whole word: "Undr." is not "Dr.".
    let mut edge = TextModel::parse_plain("He said Undr. Then left.");
    edge.tokenize_with(Some(&tailoring));
    assert_eq!(values(&edge, "//token[:: = \"Then\"]:::sentence"), ["2"]);
}

/// A CoNLL-U annotation replaces the built-in tokens and sentences
/// by offset alignment and adds lemma, parts of speech, relation
/// and the head edge; a multiword range aligns as the unit; a form
/// that does not align is an error naming the offset.
#[test]
fn conllu_annotation_replaces_the_token_layer() {
    let mut m = TextModel::parse_plain("Tom said: “Dr. Smith owes it.”\n\nHe don't.");
    let conllu = "\
# text = Tom said: “Dr. Smith owes it.”
1\tTom\tTom\tPROPN\tNNP\t_\t2\tnsubj\t_\t_
2\tsaid\tsay\tVERB\tVBD\tTense=Past\t0\troot\t_\tSpaceAfter=No
3\t:\t:\tPUNCT\t:\t_\t2\tpunct\t_\t_
4\t“\t“\tPUNCT\t``\t_\t7\tpunct\t_\tSpaceAfter=No
5\tDr.\tDr.\tPROPN\tNNP\t_\t6\tcompound\t_\t_
6\tSmith\tSmith\tPROPN\tNNP\t_\t7\tnsubj\t_\t_
7\towes\towe\tVERB\tVBZ\t_\t2\tccomp\t_\t_
8\tit\tit\tPRON\tPRP\t_\t7\tobj\t_\tSpaceAfter=No
9\t.\t.\tPUNCT\t.\t_\t2\tpunct\t_\tSpaceAfter=No
10\t”\t”\tPUNCT\t''\t_\t2\tpunct\t_\t_

# newpar
# text = He don't.
1\tHe\the\tPRON\tPRP\t_\t3\tnsubj\t_\t_
2-3\tdon't\t_\t_\t_\t_\t_\t_\t_\tSpaceAfter=No
2\tdo\tdo\tAUX\tVBP\t_\t3\taux\t_\t_
3\tn't\tnot\tPART\tRB\tPolarity=Neg\t0\troot\t_\t_
4\t.\t.\tPUNCT\t.\t_\t3\tpunct\t_\t_
";
    m.annotate_conllu(conllu).unwrap();
    // The tool's tokens: "Dr." is one, and the sentence is the tool's.
    assert_eq!(values(&m, "//token[:: = \"Dr.\"]:::sentence"), ["1"]);
    assert_eq!(
        values(&m, "//token[:: = \"Smith\"]::sentence"),
        ["Tom said: “Dr. Smith owes it.”"]
    );
    assert_eq!(values(&m, "//token[:: = \"owes\"]::lemma"), ["owe"]);
    assert_eq!(values(&m, "//token[:: = \"owes\"]::upos"), ["VERB"]);
    assert_eq!(values(&m, "//token[:: = \"said\"]::feats"), ["Tense=Past"]);
    assert_eq!(values(&m, "//token[:: = \"Smith\"]::deprel"), ["nsubj"]);
    // The head edge and its reverse.
    assert_eq!(values(&m, "//token[:: = \"Smith\"]->head::"), ["owes"]);
    assert_eq!(
        values(&m, "//token[:: = \"owes\"]<-head:: @| join(\" \")"),
        ["“ Smith it"]
    );
    assert_eq!(values(&m, "//token[:: = \"said\"]->head @| count"), ["0"]);
    // The multiword range: its words are tokens sharing the span.
    assert_eq!(
        values(&m, "//paragraph[2]/sentence/token::"),
        ["He", "do", "n't", "."]
    );
    // The tool's sentences are the tier.
    assert_eq!(values(&m, "//sentence @| count"), ["2"]);
    assert_eq!(
        values(&m, "//paragraph[1]/sentence[1]::"),
        ["Tom said: “Dr. Smith owes it.”"]
    );
    assert_eq!(values(&m, "//token[:: = \"n't\"]::lemma"), ["not"]);
    assert_eq!(values(&m, "//token[:: = \"do\"]::sentence"), ["He don't."]);
    assert_eq!(values(&m, "//token[:: = \"n't\"]:::n"), ["13"]);
    // Positions run through the document; the block's prose is untouched.
    assert_eq!(
        values(&m, "//paragraph[1]::"),
        ["Tom said: “Dr. Smith owes it.”"]
    );
    // Misalignment is an error naming the offset.
    let mut bad = TextModel::parse_plain("Tom said hello.");
    let err = bad
        .annotate_conllu("1\tTim\ttim\tPROPN\t_\t_\t0\troot\t_\t_\n")
        .unwrap_err();
    assert!(
        err.contains("does not align") && err.contains("offset 0"),
        "{err}"
    );
    // Tokenizing twice is refused.
    assert!(m.annotate_conllu(conllu).is_err());
}

/// Under an annotation the class follows UPOS: a
/// lettered `NUM` is a number, a tagger's `PUNCT` is punctuation,
/// and a form the tags leave alone keeps the form rule.
#[test]
fn annotated_classes_follow_upos() {
    let mut m = TextModel::parse_plain("It cost 3k or 5 %.");
    let conllu = "\
# text = It cost 3k or 5 %.
1\tIt\tit\tPRON\tPRP\t_\t2\tnsubj\t_\t_
2\tcost\tcost\tVERB\tVBD\t_\t0\troot\t_\t_
3\t3k\t3k\tNUM\tCD\t_\t2\tobj\t_\t_
4\tor\tor\tCCONJ\tCC\t_\t6\tcc\t_\t_
5\t5\t5\tNUM\tCD\t_\t6\tnummod\t_\t_
6\t%\t%\tSYM\tNN\t_\t3\tconj\t_\tSpaceAfter=No
7\t.\t.\tPUNCT\t.\t_\t2\tpunct\t_\t_
";
    m.annotate_conllu(conllu).unwrap();
    assert_eq!(values(&m, "//token<number>::"), ["3k", "5"]);
    assert_eq!(values(&m, "//token<punct>::"), ["%", "."]);
    assert_eq!(values(&m, "//token<word> @| count"), ["3"]);
    assert_eq!(values(&m, "//token[:: = \"3k\"]::class"), ["number"]);
}

/// A cast row's `cluster` column names a coreference chain of the
/// annotation: every mention of the chain is the character's, its
/// first token carrying the mention.
#[test]
fn cast_table_resolves_coreference_chains() {
    let conllu = "\
# global.Entity = eid-etype-head-other
# text = Tom ran. He laughed. The boy sat.
1\tTom\tTom\tPROPN\tNNP\t_\t2\tnsubj\t_\tEntity=(e1-person-1)
2\tran\trun\tVERB\tVBD\t_\t0\troot\t_\tSpaceAfter=No
3\t.\t.\tPUNCT\t.\t_\t2\tpunct\t_\t_
4\tHe\the\tPRON\tPRP\t_\t5\tnsubj\t_\tEntity=(e1-person-1)
5\tlaughed\tlaugh\tVERB\tVBD\t_\t0\troot\t_\tSpaceAfter=No
6\t.\t.\tPUNCT\t.\t_\t5\tpunct\t_\t_
7\tThe\tthe\tDET\tDT\t_\t8\tdet\t_\tEntity=(e1-person-2
8\tboy\tboy\tNOUN\tNN\t_\t9\tnsubj\t_\tEntity=e1)
9\tsat\tsit\tVERB\tVBD\t_\t0\troot\t_\tSpaceAfter=No
10\t.\t.\tPUNCT\t.\t_\t9\tpunct\t_\t_
";
    let mut m = TextModel::parse_conllu_corpus(conllu).unwrap();
    let row = quarb_text::CastRow {
        id: "tom".to_string(),
        name: "Tom Sawyer".to_string(),
        pattern: None,
        words: 0,
        fields: vec![("cluster".to_string(), "e1".to_string())],
    };
    m.apply_cast(&[row]);
    assert_eq!(values(&m, "//character::lemma"), ["Tom Sawyer"]);
    assert_eq!(
        values(&m, "//character[::onym = \"tom\"]<-character @| count"),
        ["3"]
    );
    assert_eq!(
        values(&m, "//token[::prosopon = \"tom\"]::"),
        ["Tom", "He", "The"]
    );
    assert_eq!(
        values(&m, "//token[:: = \"He\"]->character::lemma"),
        ["Tom Sawyer"]
    );
    assert_eq!(
        values(
            &m,
            "//token[::prosopon = \"tom\"][::deprel = \"nsubj\"]->head::lemma"
        ),
        ["run", "laugh"]
    );
}

/// A cast pattern whose alternatives differ in length ("Tom" or
/// "Tom Sawyer") matches a run of one token as well as the widest
/// run it declares; the run's first token carries the mention.
#[test]
fn cast_pattern_alternatives_of_different_length() {
    let conllu = "\
# text = Tom sat. Tom Sawyer ran.
1\tTom\tTom\tPROPN\tNNP\t_\t2\tnsubj\t_\t_
2\tsat\tsit\tVERB\tVBD\t_\t0\troot\t_\tSpaceAfter=No
3\t.\t.\tPUNCT\t.\t_\t2\tpunct\t_\t_
4\tTom\tTom\tPROPN\tNNP\t_\t6\tnsubj\t_\t_
5\tSawyer\tSawyer\tPROPN\tNNP\t_\t4\tflat\t_\t_
6\tran\trun\tVERB\tVBD\t_\t0\troot\t_\tSpaceAfter=No
7\t.\t.\tPUNCT\t.\t_\t6\tpunct\t_\t_
";
    let mut m = TextModel::parse_conllu_corpus(conllu).unwrap();
    let row = quarb_text::CastRow {
        id: "tom".to_string(),
        name: "Tom Sawyer".to_string(),
        pattern: Some(regex::Regex::new("^(Tom|Tom Sawyer)$").unwrap()),
        words: 2,
        fields: vec![],
    };
    m.apply_cast(&[row]);
    assert_eq!(
        values(&m, "//token[::prosopon = \"tom\"]::"),
        ["Tom", "Tom"]
    );
    assert_eq!(
        values(&m, "//character[::onym = \"tom\"]<-character @| count"),
        ["2"]
    );
}

/// A milestone wears its unit as a trait after its kind and its
/// scheme, where its source names one beside the scheme (the user's
/// ruling of 2026-11-27: "Agreed, use the trait"), and the scheme
/// stays one flat list. `text:milestone-span` is the prose from a
/// milestone to the next of its scheme of the same unit ("43 would
/// run until 44, and 43a would run until 43b"), to the end of the
/// text from the last ("confirmed, last milestone to the end");
/// `text:span` the prose between two positions, the second left out,
/// the blocks joined by a line break.
#[test]
fn a_milestone_wears_its_unit_and_its_stretch_ends_at_the_next_of_it() {
    let mark = |value: &str, unit: &str| Block::Milestone {
        scheme: "stephanus".into(),
        value: value.into(),
        at: 0,
        genoses: vec![unit.to_string()],
    };
    let m = TextModel::build(vec![
        Block::Heading {
            level: 1,
            lemma: "Crito".into(),
        },
        Block::Paragraph {
            text: "Why have you come at this hour, Crito?".into(),
        },
        mark("43", "page"),
        mark("43a", "section"),
        Block::Paragraph {
            text: "It is still very early.".into(),
        },
        mark("43b", "section"),
        Block::Paragraph {
            text: "What hour is it, about?".into(),
        },
        mark("44", "page"),
        mark("44a", "section"),
        Block::Paragraph {
            text: "Dawn is breaking.".into(),
        },
    ]);
    assert_eq!(
        values(&m, "*//stephanus/* | %(:name; t = :traits)"),
        [
            r#"%(name = "43"; t = @("milestone"; "stephanus"; "page"))"#,
            r#"%(name = "43a"; t = @("milestone"; "stephanus"; "section"))"#,
            r#"%(name = "43b"; t = @("milestone"; "stephanus"; "section"))"#,
            r#"%(name = "44"; t = @("milestone"; "stephanus"; "page"))"#,
            r#"%(name = "44a"; t = @("milestone"; "stephanus"; "section"))"#,
        ]
    );
    assert_eq!(values(&m, "*//stephanus/*<page> | :name"), ["43", "44"]);
    assert_eq!(
        values(&m, "*//stephanus/*<section> | :name"),
        ["43a", "43b", "44a"]
    );
    // a page to the next page, a section to the next section
    assert_eq!(
        values(&m, "*//stephanus/43 | text:milestone-span"),
        ["Why have you come at this hour, Crito?\nIt is still very early."]
    );
    assert_eq!(
        values(&m, "*//stephanus/43a | text:milestone-span"),
        ["Why have you come at this hour, Crito?"]
    );
    assert_eq!(
        values(&m, "*//stephanus/43b | text:milestone-span"),
        ["It is still very early."]
    );
    // the last of each unit to the end of the text
    assert_eq!(
        values(&m, "*//stephanus/44 | text:milestone-span"),
        ["What hour is it, about?\nDawn is breaking."]
    );
    assert_eq!(
        values(&m, "*//stephanus/44a | text:milestone-span"),
        ["What hour is it, about?\nDawn is breaking."]
    );
    // the milestone named by a path, after a pipe and with none: the
    // thread's own node where no operand names one
    assert_eq!(
        values(&m, r"^ | text:milestone-span(^\stephanus/43b)"),
        ["It is still very early."]
    );
    assert_eq!(
        values(&m, r"^ | text:milestone-span(^\stephanus/43b)"),
        ["It is still very early."]
    );
    // a node that is no milestone answers null
    assert_eq!(
        values(&m, "//paragraph[1] | %(t = text:milestone-span)"),
        ["%(t = null)"]
    );
    // two positions, each a milestone read as the place it points
    // at: the second is left out
    assert_eq!(
        values(&m, "^ | text:span(*//stephanus/43b; *//stephanus/44)"),
        ["It is still very early."]
    );
    // the second before the first is no stretch
    assert_eq!(
        values(
            &m,
            "^ | %(t = text:span(*//stephanus/44; *//stephanus/43b))"
        ),
        ["%(t = null)"]
    );
}

/// A milestone met before any block of the text stands at the start
/// of the first block that follows: a dialogue's first page and its
/// first section, written before its first paragraph. (It was
/// dropped: 69 milestones where the Crito's file holds 71.)
#[test]
fn a_milestone_before_the_first_block_stands_at_its_start() {
    let first = "Why have you come at this hour, Crito?";
    let build = || {
        let mark = |value: &str, unit: &str, at: u32| Block::Milestone {
            scheme: "stephanus".into(),
            value: value.into(),
            at,
            genoses: vec![unit.to_string()],
        };
        TextModel::build(vec![
            mark("43", "page", 0),
            mark("43a", "section", 0),
            Block::Paragraph { text: first.into() },
            mark("43b", "section", first.len() as u32),
            Block::Paragraph {
                text: "It is still very early.".into(),
            },
        ])
    };
    let m = build();
    assert_eq!(values(&m, "*//stephanus/* | :name"), ["43", "43a", "43b"]);
    assert_eq!(
        values(&m, "*//stephanus/* | %(:name; to = (->milestone::))"),
        [
            r#"%(name = "43"; to = "Why have you come at this hour, Crito?")"#,
            r#"%(name = "43a"; to = "Why have you come at this hour, Crito?")"#,
            r#"%(name = "43b"; to = "It is still very early.")"#,
        ]
    );
    assert_eq!(values(&m, "//paragraph::milestone"), ["43a", "43b"]);
    assert_eq!(
        values(&m, "*//stephanus/43 | text:milestone-span"),
        ["Why have you come at this hour, Crito?\nIt is still very early."]
    );
    let mut m = build();
    m.tokenize();
    assert_eq!(
        values(&m, "*//stephanus/* | %(:name; to = (->milestone::))"),
        [
            r#"%(name = "43"; to = "Why")"#,
            r#"%(name = "43a"; to = "Why")"#,
            r#"%(name = "43b"; to = "It")"#,
        ]
    );
}

/// A block that holds blocks reads its milestone where its first
/// block starts: a speech as its first paragraph and its first word
/// do. (It read its own place among the nodes, before that
/// paragraph: the section before, where a speech opens on a new one;
/// on the Crito, one speech of 102.)
#[test]
fn a_block_that_holds_blocks_reads_its_milestone_where_its_first_block_starts() {
    let mark = |value: &str, at: u32| Block::Milestone {
        scheme: "stephanus".into(),
        value: value.into(),
        at,
        genoses: Vec::new(),
    };
    let m = TextModel::build(vec![
        Block::Paragraph {
            text: "A word before.".into(),
        },
        mark("44e", 0),
        Block::Open {
            kind: Container::Speech,
            lemma: Some("Crito".into()),
        },
        Block::Paragraph {
            text: "But, my dear Socrates.".into(),
        },
        mark("45a", 0),
        Block::Close { hypograph: None },
    ]);
    assert_eq!(
        values(
            &m,
            "//speech | %(m = ::milestone; p = (/paragraph::milestone))"
        ),
        [r#"%(m = "45a"; p = "45a")"#]
    );
    assert_eq!(values(&m, "/paragraph[1]::milestone"), ["44e"]);
}

/// The metadata step `^\` (the user's rulings of 2026-11-27: a second
/// root "with all non-tree nodes under it"; "use ^\ in this pin"):
/// from the root to the nodes outside the tree that hang on no other
/// node, a note and a scheme here, in their order; a name, a pattern
/// or `*`
/// with its traits and predicates; `/` and `//` beneath. It visits no
/// node of the tree, and stands at a path's head alone.
#[test]
fn the_metadata_step_reaches_what_stands_beyond_the_root() {
    use quarb_text::NoteFamily;
    let first = "Why have you come at this hour, Crito?";
    let mark = |value: &str, unit: &str| Block::Milestone {
        scheme: "stephanus".into(),
        value: value.into(),
        at: 0,
        genoses: vec![unit.to_string()],
    };
    let m = TextModel::build(vec![
        Block::Paragraph { text: first.into() },
        mark("43", "page"),
        mark("43a", "section"),
        Block::NoteRef {
            onym: "n1".into(),
            family: Some(NoteFamily::Footnote),
            margin: false,
            at: Some(first.len() as u32),
        },
        Block::Open {
            kind: Container::Note {
                onym: "n1".into(),
                family: NoteFamily::Footnote,
                margin: false,
            },
            lemma: None,
        },
        Block::Paragraph {
            text: "At dawn.".into(),
        },
        Block::Close { hypograph: None },
        Block::Paragraph {
            text: "It is still very early.".into(),
        },
        mark("43b", "section"),
    ]);
    // the roots, in the adapter's order
    assert_eq!(values(&m, "^\\* | :name"), ["footnote", "stephanus"]);
    assert_eq!(values(&m, "^\\*[1] | :name"), ["footnote"]);
    assert_eq!(values(&m, "^\\*<scheme> | :name"), ["stephanus"]);
    // beneath a node reached, the tree's own steps
    assert_eq!(values(&m, "^\\stephanus/* | :name"), ["43", "43a", "43b"]);
    assert_eq!(
        values(&m, "^\\stephanus/43b->milestone::"),
        ["It is still very early."]
    );
    assert_eq!(values(&m, "^\\stephanus/*<page> | :name"), ["43"]);
    assert_eq!(values(&m, "^\\footnote/paragraph::"), ["At dawn."]);
    assert_eq!(values(&m, "^\\footnote//* @| count"), ["1"]);
    assert_eq!(values(&m, "^\\*<scheme>/* @| count"), ["3"]);
    // it visits no node of the tree, and a milestone is its scheme's
    // child, no root
    assert_eq!(values(&m, "^\\paragraph @| count"), ["0"]);
    assert_eq!(values(&m, "^\\*<milestone> @| count"), ["0"]);
    // as an operand, and the search of the whole arbor beside it
    assert_eq!(
        values(
            &m,
            "^ | %(out = (^\\stephanus/* @| count); all = (*//stephanus/* @| count))"
        ),
        ["%(out = 3; all = 3)"]
    );
    // at a path's head alone: after a step it is no step yet (one
    // document's outside nodes, after the release); the deep form is
    // kept; a bare one and the spelling it had for an hour are no
    // query
    for (query, told) in [
        (r"/paragraph^\stephanus", ""),
        (
            r"^\\stephanus",
            "kept for every node beyond the root at any depth",
        ),
        (r"^\", ""),
        ("/=>stephanus", ""),
        // a backslash a host language's string ate
        ("^stephanus", r"'^\stephanus' its metadata"),
    ] {
        let err = quarb::run(query, &m).unwrap_err().to_string();
        assert!(err.contains(told), "{query}: {err}");
    }
    // the root's parent keeps its reading, with a space and in its
    // rounded spelling: the root has none
    assert_eq!(values(&m, r"^ \stephanus @| count"), ["0"]);
    assert_eq!(values(&m, "^/..stephanus @| count"), ["0"]);
}
