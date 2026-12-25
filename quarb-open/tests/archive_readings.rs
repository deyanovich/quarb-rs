//! A reading that takes a directory takes an archive of it (the
//! user's ruling of 2026-12-21, L26 (a)): `corpus:`, `lit:`, `code:`
//! and `text:` answer over a zip and over a compressed tar of a
//! directory what they answer over the directory. What stays an
//! archive's own is held here too: a member is no file, so
//! `:::fspath` and `:::offset` are null in it, and its `::href` is its
//! path under the archive's root; nothing tells of the private
//! directory a member's bytes were read in.

use quarb::QueryResult;
use quarb_open::{OpenOpts, open_mount, take_notes};
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// A directory of one test's own under the temporary one.
fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "quarb-archive-readings-{}-{tag}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A zip of the files, each at its path.
fn zip_of(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut cursor);
        let o = zip::write::SimpleFileOptions::default();
        for (name, bytes) in files {
            z.start_file(*name, o).unwrap();
            z.write_all(bytes).unwrap();
        }
        z.finish().unwrap();
    }
    cursor.into_inner()
}

/// A tar under gzip of the files, each at its path.
fn tar_gz_of(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut ar = tar::Builder::new(gz);
    for (name, bytes) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        ar.append_data(&mut header, name, bytes.as_slice()).unwrap();
    }
    ar.into_inner().unwrap().finish().unwrap()
}

/// The files as a directory, as a zip of it and as a compressed tar
/// of it: the three targets, the directory first. The files are
/// given in the order a directory lists them, so the archives list
/// them alike.
fn shelves(tag: &str, files: &[(&str, Vec<u8>)]) -> [String; 3] {
    let dir = scratch(tag);
    let shelf = dir.join("shelf");
    for (name, bytes) in files {
        let path = shelf.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    std::fs::write(dir.join("shelf.zip"), zip_of(files)).unwrap();
    std::fs::write(dir.join("shelf.tar.gz"), tar_gz_of(files)).unwrap();
    [
        shelf.display().to_string(),
        dir.join("shelf.zip").display().to_string(),
        dir.join("shelf.tar.gz").display().to_string(),
    ]
}

/// What a query answers over a target as the library mounts it:
/// values as they print (a null as `null`), nodes as their locators.
fn answers(target: &str, query: &str) -> Vec<String> {
    let m = open_mount(Path::new(target), &OpenOpts::default())
        .unwrap_or_else(|e| panic!("{target}: {e:#}"));
    match quarb::run(query, &m.adapter).unwrap_or_else(|e| panic!("{query} over {target}: {e:?}")) {
        QueryResult::Values(vs) => vs
            .iter()
            .map(|v| match v {
                quarb::Value::Null => "null".to_string(),
                v => v.to_string(),
            })
            .collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| (m.render)(*n)).collect(),
    }
}

/// Every query answers what is expected of it over the directory and
/// over each archive of it, under the reading and its options. (The
/// expected answers are the directory's, as a run printed them.)
fn same_over_all(
    reading: &str,
    options: &str,
    targets: &[String; 3],
    expected: &[(&str, &[&str])],
) {
    for (query, answer) in expected {
        for target in targets {
            assert_eq!(
                answers(&format!("{reading}:{target}{options}"), query),
                *answer,
                "{query} over {reading}:{target}{options}"
            );
        }
    }
}

fn text(s: &str) -> Vec<u8> {
    s.as_bytes().to_vec()
}

const HAMLET_MD: &str = "# Hamlet\n\nTo be, or not to be, that is the question.[^1]\n\n\
                         ## Aside\n\nThe rest is silence.\n\n[^1]: Act three, scene one.\n";
const ILIAD_TXT: &str = "Sing, O goddess, the anger of Achilles son of Peleus.\n\n\
                         Many a brave soul did it send hurrying down to Hades.\n";
const LETTER_RTF: &str = "{\\rtf1\\ansi Brevity is the soul of wit.\\par}";
const ODYSSEY_HTML: &str = "<html><body><h1>Odyssey</h1>\
                            <p>Tell me, O Muse, of that ingenious hero.</p></body></html>";

/// A Word file built here: one paragraph a line.
fn docx(lines: &[&str]) -> Vec<u8> {
    let ns = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
    let body: String = lines
        .iter()
        .map(|line| format!("<w:p><w:r><w:t>{line}</w:t></w:r></w:p>"))
        .collect();
    let document =
        format!("<?xml version=\"1.0\"?><w:document {ns}><w:body>{body}</w:body></w:document>");
    zip_of(&[("word/document.xml", document.into_bytes())])
}

#[test]
fn corpus_reads_an_archive_as_the_directory() {
    let targets = shelves(
        "corpus",
        &[
            ("hamlet.md", text(HAMLET_MD)),
            ("iliad.txt", text(ILIAD_TXT)),
            ("letter.rtf", text(LETTER_RTF)),
            ("notes.json", text(r#"{"keeper": "Horatio"}"#)),
            ("verse/odyssey.html", text(ODYSSEY_HTML)),
        ],
    );
    same_over_all(
        "corpus",
        "",
        &targets,
        &[
            (
                "/* | :name",
                &[
                    "hamlet.md",
                    "iliad.txt",
                    "letter.rtf",
                    "notes.json",
                    "verse",
                ],
            ),
            ("//* @| count", &["89"]),
            ("//section::lemma", &["Hamlet", "Aside", "Odyssey"]),
            (
                "//paragraph",
                &[
                    "/hamlet.md!/section/paragraph",
                    "/hamlet.md!/section/section/paragraph",
                    "/iliad.txt!/paragraph[1]",
                    "/iliad.txt!/paragraph[2]",
                    "/letter.rtf!/paragraph",
                    "/verse/odyssey.html!/section/paragraph",
                ],
            ),
            ("//sentence @| count", &["9"]),
            ("//token<word> @| count", &["52"]),
            (r#"//token[::lower = "achilles"] @| count"#, &["1"]),
            (
                r#"//*[:name == *".md"] | "${:name} ${(//token<word> @| count)}""#,
                &["hamlet.md 16"],
            ),
            ("/letter.rtf//paragraph::", &["Brevity is the soul of wit."]),
            (
                "/verse/odyssey.html//paragraph::",
                &["Tell me, O Muse, of that ingenious hero."],
            ),
            // a member no reading takes grafts as it did
            ("/notes.json/keeper::", &["Horatio"]),
        ],
    );
    // the options ride to every member, as to every file: the note's
    // four words are tokens once it is mounted
    same_over_all(
        "corpus",
        "?notes=mounted",
        &targets,
        &[
            ("//* @| count", &["99"]),
            ("//token<word> @| count", &["56"]),
        ],
    );
}

#[test]
fn lit_reads_an_archive_as_the_directory() {
    let play = "@@@!litogramma\n\n@#() Elsinore\n\n@: Bernardo\nWho's there?\n:@\n\n\
                @: Francisco\nNay, answer me: stand, and unfold yourself.\n:@\n\n#@\n";
    let tei = "<TEI xmlns=\"http://www.tei-c.org/ns/1.0\"><text><body><div>\
               <head>The Wrath</head><p>Sing, goddess, the wrath of Achilles.</p>\
               </div></body></text></TEI>\n";
    let targets = shelves(
        "lit",
        &[
            ("notes.csv", text("a,b\n1,2\n")),
            ("play.atd", text(play)),
            ("wrath.xml", text(tei)),
        ],
    );
    same_over_all(
        "lit",
        "",
        &targets,
        &[
            ("/* | :name", &["notes.csv", "play.atd", "wrath.xml"]),
            ("//* @| count", &["42"]),
            ("//speech @| count", &["2"]),
            (
                "//speech",
                &[
                    "/play.atd!/section/speech[1]",
                    "/play.atd!/section/speech[2]",
                ],
            ),
            ("//section::lemma", &["Elsinore", "The Wrath"]),
            ("//sentence @| count", &["5"]),
            ("//token<word> @| count", &["18"]),
            (
                "/wrath.xml//paragraph::",
                &["Sing, goddess, the wrath of Achilles."],
            ),
            // the table stays what it was
            ("/notes.csv//* @| count", &["1"]),
        ],
    );
}

#[test]
fn code_reads_an_archive_as_the_directory() {
    let targets = shelves(
        "code",
        &[
            (
                "lib.py",
                text("def muse():\n    return \"Tell me, O Muse\"\n"),
            ),
            (
                "src/main.rs",
                text(
                    "/// The first line of the Iliad.\nfn wrath() -> &'static str {\n    \
                     \"Sing, O goddess\"\n}\n\nfn main() {\n    println!(\"{}\", wrath());\n}\n",
                ),
            ),
        ],
    );
    same_over_all(
        "code",
        "",
        &targets,
        &[
            ("/* | :name", &["lib.py", "src"]),
            ("//* @| count", &["7"]),
            ("//*<function>:name", &["muse", "wrath", "main"]),
            (
                "//*<function>",
                &["/lib.py!/muse", "/src/main.rs!/wrath", "/src/main.rs!/main"],
            ),
            ("//wrath::signature", &["fn wrath() -> &'static str"]),
            ("//wrath::doc", &["The first line of the Iliad."]),
        ],
    );
}

#[test]
fn text_reads_an_archives_documents_as_the_directory() {
    let chorus = docx(&[
        "O for a Muse of fire, that would ascend",
        "The brightest heaven of invention.",
    ]);
    let targets = shelves(
        "text",
        &[
            ("chorus.docx", chorus),
            ("hamlet.md", text(HAMLET_MD)),
            ("iliad.txt", text(ILIAD_TXT)),
            ("letter.rtf", text(LETTER_RTF)),
            (
                "ode.tex",
                text("\\section{Ode}\n\nThou still unravish'd bride of quietness.\n"),
            ),
        ],
    );
    same_over_all(
        "text",
        "",
        &targets,
        &[
            (
                "/* | :name",
                &[
                    "chorus.docx",
                    "hamlet.md",
                    "iliad.txt",
                    "letter.rtf",
                    "ode.tex",
                ],
            ),
            ("//* @| count", &["16"]),
            ("//section::lemma", &["Hamlet", "Aside", "Ode"]),
            (
                "//paragraph",
                &[
                    "/chorus.docx!/paragraph[1]",
                    "/chorus.docx!/paragraph[2]",
                    "/hamlet.md!/section/paragraph",
                    "/hamlet.md!/section/section/paragraph",
                    "/iliad.txt!/paragraph[1]",
                    "/iliad.txt!/paragraph[2]",
                    "/letter.rtf!/paragraph",
                    "/ode.tex!/section/paragraph",
                ],
            ),
            // a Word, an RTF and a LaTeX member were empty leaves
            (
                "/chorus.docx//paragraph::",
                &[
                    "O for a Muse of fire, that would ascend",
                    "The brightest heaven of invention.",
                ],
            ),
            ("/letter.rtf//paragraph::", &["Brevity is the soul of wit."]),
            (
                "/ode.tex//paragraph::",
                &["Thou still unravish'd bride of quietness."],
            ),
            ("//token @| count", &["0"]),
        ],
    );
    // the mount's options reach a Markdown member as they reach the file
    same_over_all(
        "text",
        "?notes=mounted",
        &targets,
        &[
            ("//* @| count", &["19"]),
            (
                "/hamlet.md//* | :name",
                &[
                    "section",
                    "paragraph",
                    "section",
                    "paragraph",
                    "footnotes",
                    "footnote",
                    "paragraph",
                ],
            ),
        ],
    );
}

/// A member the reading knows and refuses is a document whose fields
/// answer null, as the file is in a directory, under each reading; a
/// TEI member is read as its vocabulary, and markup that declares
/// none is left to the default grafting.
#[test]
fn an_unreadable_member_answers_null_as_the_file_does() {
    let good = "<TEI xmlns=\"http://www.tei-c.org/ns/1.0\">\n<text><body>\n\
                <div type=\"chapter\"><head>Elsinore</head>\n\
                <p>Who's there?</p>\n<p>Nay, answer me.</p></div>\n\
                </body></text></TEI>";
    // an inline the importer does not take: `<sub>`
    let bad = "<TEI xmlns=\"http://www.tei-c.org/ns/1.0\">\n\
               <teiHeader><fileDesc><titleStmt><title>A letter</title></titleStmt></fileDesc>\
               </teiHeader>\n\
               <text><body><p>Something is rotten<sub>1</sub> in the state of Denmark.</p>\
               </body></text></TEI>";
    let targets = shelves(
        "letters",
        &[
            ("bad.xml", text(bad)),
            ("good.xml", text(good)),
            (
                "plain.xml",
                text("<things><p>no identity declared</p></things>\n"),
            ),
        ],
    );
    for level in ["text", "corpus", "lit"] {
        let _ = take_notes();
        same_over_all(
            level,
            "",
            &targets,
            &[
                ("/* | :name", &["bad.xml", "good.xml", "plain.xml"]),
                ("//paragraph @| count", &["2"]),
                (r#"//*[:name = "bad.xml"]//* @| count"#, &["0"]),
                (
                    r#"//*[:name = "bad.xml"] | %(::lemma)"#,
                    &["%(lemma = null)"],
                ),
            ],
        );
        // every line left for `--explain` is of the refused document
        let notes = take_notes();
        assert!(!notes.is_empty(), "{level}");
        for line in notes {
            assert!(line.contains("bad.xml"), "{level}: {line}");
            assert!(line.contains("answer null"), "{level}: {line}");
            assert!(!line.contains("quarb-unpacked"), "{level}: {line}");
        }
    }
}

#[test]
fn nothing_tells_where_a_members_bytes_were_read() {
    let targets = shelves(
        "private",
        &[
            ("hamlet.md", text(HAMLET_MD)),
            ("verse/odyssey.html", text(ODYSSEY_HTML)),
        ],
    );
    let [dir, archives @ ..] = &targets;
    let narrowed =
        "#:~:text=Odyssey%20Tell%20me%2C%20O%20Muse%2C%20of%20that%20ingenious%20hero%2E";
    // the directory: a file's path, a paragraph's place in its file
    let over_dir = |query: &str| answers(&format!("corpus:{dir}"), query);
    assert_eq!(
        over_dir("/hamlet.md:::fspath"),
        [format!("{dir}/hamlet.md")]
    );
    assert_eq!(over_dir("/hamlet.md//paragraph:::offset"), ["10", "68"]);
    assert_eq!(
        over_dir("//section::href"),
        [
            format!("{dir}/hamlet.md"),
            format!("{dir}/hamlet.md"),
            format!("{dir}/verse/odyssey.html{narrowed}"),
        ]
    );
    // an archive: a member is no file, and is known by its path under
    // the archive's root
    let temp = std::env::temp_dir().display().to_string();
    for archive in archives {
        let over = |query: &str| answers(&format!("corpus:{archive}"), query);
        assert_eq!(over("/hamlet.md:::fspath"), ["null"], "{archive}");
        assert_eq!(
            over("//paragraph:::fspath"),
            ["null", "null", "null"],
            "{archive}"
        );
        assert_eq!(
            over("/hamlet.md//paragraph:::offset"),
            ["null", "null"],
            "{archive}"
        );
        assert_eq!(
            over("//section::href"),
            [
                "/hamlet.md".to_string(),
                "/hamlet.md".to_string(),
                format!("/verse/odyssey.html{narrowed}"),
            ],
            "{archive}"
        );
        for told in over("//*::href") {
            assert!(!told.contains(&temp), "{archive}: {told}");
        }
    }
    // a member the reading takes and cannot read: the line left for
    // `--explain` names the member where the directory's names the
    // file, and says the same of it
    let edition = "@@@!no-such-dialektos\n\nSing, goddess.\n";
    let broken = shelves("refused", &[("wrath.atd", text(edition))]);
    let [dir, archives @ ..] = &broken;
    let _ = take_notes();
    answers(&format!("lit:{dir}"), "//* @| count");
    let of_the_file = take_notes();
    let [of_the_file] = of_the_file.as_slice() else {
        panic!("one line of the file: {of_the_file:?}");
    };
    let why = of_the_file
        .strip_prefix(&format!(
            "lit: {dir}/wrath.atd not read, its fields answer null: "
        ))
        .unwrap_or_else(|| panic!("{of_the_file}"));
    for archive in archives {
        answers(&format!("lit:{archive}"), "//* @| count");
        assert_eq!(
            take_notes(),
            [format!(
                "lit: /wrath.atd not read, its fields answer null: {why}"
            )],
            "{archive}"
        );
    }
}

#[test]
fn a_name_the_target_would_misread_is_read_all_the_same() {
    // `?` opens a target's options: the member is read under a
    // neutral name and keeps its own in what it answers
    let dir = scratch("names");
    let zip = dir.join("shelf.zip");
    std::fs::write(&zip, zip_of(&[("to be?.md", text(HAMLET_MD))])).unwrap();
    let target = format!("corpus:{}", zip.display());
    assert_eq!(answers(&target, "/* | :name"), ["to be?.md"]);
    assert_eq!(answers(&target, "//section::lemma"), ["Hamlet", "Aside"]);
    assert_eq!(answers(&target, "//token<word> @| count"), ["16"]);
    for told in answers(&target, "//section::href") {
        assert!(told.starts_with("/to be?.md"), "{told}");
    }
}

const TRAIN: &str = "# sent_id = 1\n# text = Sing, goddess.\n\
1\tSing\tsing\tVERB\t_\t_\t0\troot\t_\tSpaceAfter=No\n\
2\t,\t,\tPUNCT\t_\t_\t1\tpunct\t_\t_\n\
3\tgoddess\tgoddess\tNOUN\t_\t_\t1\tvocative\t_\tSpaceAfter=No\n\
4\t.\t.\tPUNCT\t_\t_\t1\tpunct\t_\t_\n\n";
const DEV: &str = "# sent_id = 2\n# text = Achilles raged.\n\
1\tAchilles\tAchilles\tPROPN\t_\t_\t2\tnsubj\t_\t_\n\
2\traged\trage\tVERB\t_\t_\t0\troot\t_\tSpaceAfter=No\n\
3\t.\t.\tPUNCT\t_\t_\t2\tpunct\t_\t_\n\n";

#[test]
fn a_treebank_in_an_archive_reads_as_the_directory() {
    let targets = shelves(
        "treebank",
        &[
            ("README.md", text("# not a treebank\n")),
            ("ud/a-train.conllu", text(TRAIN)),
            ("ud/b-dev.conllu", text(DEV)),
        ],
    );
    same_over_all(
        "corpus",
        "",
        &targets,
        &[
            ("//* @| count", &["11"]),
            ("/section::lemma", &["ud/a-train.conllu", "ud/b-dev.conllu"]),
            ("//sentence @| count", &["2"]),
            ("//token @| count", &["7"]),
            (
                "//token::lemma",
                &["sing", ",", "goddess", ".", "Achilles", "rage", "."],
            ),
        ],
    );
    same_over_all(
        "text",
        "",
        &targets,
        &[
            ("//* @| count", &["4"]),
            ("/section::lemma", &["ud/a-train.conllu", "ud/b-dev.conllu"]),
            ("//sentence::", &["Sing, goddess.", "Achilles raged."]),
            ("//token @| count", &["0"]),
        ],
    );
    // the one document knows its source as the target wrote it, the
    // archive as the directory
    for target in &targets {
        for reading in ["corpus", "text"] {
            assert_eq!(
                answers(&format!("{reading}:{target}"), "^::href"),
                [target.as_str()],
                "{reading}:{target}"
            );
        }
    }
}

#[test]
fn an_archive_inside_an_archive_reads_its_members_alike() {
    let dir = scratch("nested");
    let inner = zip_of(&[
        ("hamlet.md", text(HAMLET_MD)),
        ("iliad.txt", text(ILIAD_TXT)),
    ]);
    std::fs::write(dir.join("inner.zip"), &inner).unwrap();
    std::fs::write(
        dir.join("outer.zip"),
        zip_of(&[("inner.zip", inner.clone())]),
    )
    .unwrap();
    std::fs::write(dir.join("outer.tar.gz"), tar_gz_of(&[("inner.zip", inner)])).unwrap();
    // the archive mounted by itself, and inside another
    let alone = format!("corpus:{}", dir.join("inner.zip").display());
    for (query, answer) in [
        ("//token<word> @| count", ["37"].as_slice()),
        ("//sentence @| count", &["6"]),
        ("//section::lemma", &["Hamlet", "Aside"]),
    ] {
        assert_eq!(answers(&alone, query), answer, "{query}");
        for outer in ["outer.zip", "outer.tar.gz"] {
            let nested = format!("corpus:{}", dir.join(outer).display());
            assert_eq!(
                answers(&nested, &format!("/inner.zip{query}")),
                answer,
                "{query} over {nested}"
            );
        }
    }
}

#[test]
fn one_document_and_a_lone_compressed_file_read_as_before() {
    let dir = scratch("single");
    // a Word file is a zip, and one document under a reading
    let chorus = docx(&["O for a Muse of fire, that would ascend"]);
    std::fs::write(dir.join("chorus.docx"), chorus).unwrap();
    let word = format!("corpus:{}", dir.join("chorus.docx").display());
    assert_eq!(
        answers(&word, "/paragraph::"),
        ["O for a Muse of fire, that would ascend"]
    );
    assert_eq!(answers(&word, "//token<word> @| count"), ["9"]);
    // a lone compressed file is the file inside it
    std::fs::write(dir.join("iliad.txt"), ILIAD_TXT).unwrap();
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(ILIAD_TXT.as_bytes()).unwrap();
    std::fs::write(dir.join("iliad.txt.gz"), gz.finish().unwrap()).unwrap();
    for (query, answer) in [
        (
            "/paragraph::",
            [
                "Sing, O goddess, the anger of Achilles son of Peleus.",
                "Many a brave soul did it send hurrying down to Hades.",
            ]
            .as_slice(),
        ),
        ("//token<word> @| count", &["21"]),
    ] {
        for name in ["iliad.txt", "iliad.txt.gz"] {
            assert_eq!(
                answers(&format!("corpus:{}", dir.join(name).display()), query),
                answer,
                "{query} over {name}"
            );
        }
    }
}
