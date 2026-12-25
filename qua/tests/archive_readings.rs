//! A reading that takes a directory takes an archive of it (the
//! user's ruling of 2026-12-21, L26 (a)), at the command line: the
//! twins of the directory tests in `text_dir.rs` (a manuscript under
//! `text:` and `corpus:`, editions under `lit:`) and of `mount.rs`
//! (`code:`), each run over the directory, a zip of it and a
//! compressed tar of it, with one expectation for the three.

use qua::{OpenOpts, open_target};
use std::io::Write as _;
use std::path::PathBuf;

fn qua(args: &[&str]) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "qua {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn qua_full(args: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "quarb-archive-readings-qua-{}-{tag}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The files as a directory, as a zip of it and as a compressed tar
/// of it: the three targets, the directory first. The files are
/// given in the order a directory lists them, so the archives list
/// them alike.
fn shelves(tag: &str, files: &[(&str, &str)]) -> [String; 3] {
    let dir = scratch(tag);
    let shelf = dir.join("shelf");
    for (name, body) in files {
        let path = shelf.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut cursor);
        let o = zip::write::SimpleFileOptions::default();
        for (name, body) in files {
            z.start_file(*name, o).unwrap();
            z.write_all(body.as_bytes()).unwrap();
        }
        z.finish().unwrap();
    }
    std::fs::write(dir.join("shelf.zip"), cursor.into_inner()).unwrap();
    let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut ar = tar::Builder::new(gz);
    for (name, body) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(body.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        ar.append_data(&mut header, name, body.as_bytes()).unwrap();
    }
    std::fs::write(
        dir.join("shelf.tar.gz"),
        ar.into_inner().unwrap().finish().unwrap(),
    )
    .unwrap();
    [
        shelf.display().to_string(),
        dir.join("shelf.zip").display().to_string(),
        dir.join("shelf.tar.gz").display().to_string(),
    ]
}

/// The manuscript of `text_dir.rs`, with what that test holds of the
/// directory held of each archive of it.
#[test]
fn an_archive_of_documents_reads_as_the_directory_of_them() {
    let targets = shelves(
        "manuscript",
        &[
            (
                "01-one.md",
                "# One\n\nTom *painted* the fence.\n\n## Aside\n\nBen watched.\n",
            ),
            ("02-two.md", "# Two\n\nHuck came by. He had a dead cat.\n"),
            ("part2/03-three.md", "# Three\n\nAunt Polly sighed.\n"),
        ],
    );
    for target in &targets {
        let text = format!("text:{target}");
        // the files and the subdirectory, by name
        assert_eq!(
            qua(&["/* | :name", &text]),
            "01-one.md\n02-two.md\npart2\n",
            "{target}"
        );
        // sections across the whole shelf, the subdirectory included
        assert_eq!(
            qua(&["//section::lemma", &text]),
            "One\nAside\nTwo\nThree\n",
            "{target}"
        );
        // words per chapter file: the prose, without the markup
        assert_eq!(
            qua(&[
                r#"//*[:name == *".md"] | "${:name} ${(//paragraph | :: | wc @| sum)}""#,
                &text
            ]),
            "01-one.md 6\n02-two.md 8\n03-three.md 3\n",
            "{target}"
        );
        // the same shelf as a named mount beside another
        assert_eq!(
            qua(&[
                "/ms//section @| count",
                &format!("ms={text}"),
                &format!("again={text}")
            ]),
            "4\n",
            "{target}"
        );
        // the corpus reading over the same shelf: tokens and sentences
        // under every chapter, counted across the whole manuscript
        let corpus = format!("corpus:{target}");
        assert_eq!(qua(&["//sentence @| count", &corpus]), "9\n", "{target}");
        assert_eq!(
            qua(&[
                r#"//*[:name == *".md"] | "${:name} ${(//token<word> @| count)}""#,
                &corpus
            ]),
            "01-one.md 8\n02-two.md 9\n03-three.md 4\n",
            "{target}"
        );
        assert_eq!(
            qua(&[r#"//token[::lower = "tom"] @| count"#, &corpus]),
            "1\n",
            "{target}"
        );
    }
}

/// The editions of `text_dir.rs`: the edition read with its speeches,
/// the table left a leaf, in the directory and in each archive of it.
#[test]
fn an_archive_of_editions_reads_at_the_literary_level() {
    let play =
        "@@@!litogramma\n\n@#() A Play\n\n@: Tom\nHello there.\n:@\n\n@: Huck\nHello.\n:@\n\n#@\n";
    let targets = shelves(
        "editions",
        &[("notes.csv", "a,b\n1,2\n"), ("play.atd", play)],
    );
    for target in &targets {
        let lit = format!("lit:{target}");
        assert_eq!(qua(&["//speech @| count", &lit]), "2\n", "{target}");
        assert_eq!(
            qua(&["/* | :name", &lit]),
            "notes.csv\nplay.atd\n",
            "{target}"
        );
        // the text level reads the same edition's blocks without tokens
        let text = format!("text:{target}");
        assert_eq!(qua(&["//token @| count", &text]), "0\n", "{target}");
    }
}

/// `code:` over an archive of source files answers what it answers
/// over the directory: the functions of every member, by name.
#[test]
fn an_archive_of_source_files_reads_at_the_code_level() {
    let targets = shelves(
        "source",
        &[
            ("lib.py", "def muse():\n    return \"Tell me, O Muse\"\n"),
            (
                "src/main.rs",
                "fn wrath() -> &'static str {\n    \"Sing, O goddess\"\n}\n\n\
                 fn main() {\n    println!(\"{}\", wrath());\n}\n",
            ),
        ],
    );
    let [dir, archives @ ..] = &targets;
    for query in ["/* | :name", "//*<function>:name", "//*<function> @| count"] {
        let over_dir = qua(&[query, &format!("code:{dir}")]);
        assert!(!over_dir.trim().is_empty(), "{query}");
        for archive in archives {
            assert_eq!(
                qua(&[query, &format!("code:{archive}")]),
                over_dir,
                "{query} over {archive}"
            );
        }
    }
}

/// The twin of `no_graft_refuses_code_prefix` in `mount.rs`: the
/// prefix is the grafted view over an archive as over a directory,
/// and `--no-graft` refuses it there too.
#[test]
fn no_graft_refuses_code_prefix_over_an_archive() {
    let [_, zip, _] = shelves("no-graft", &[("main.rs", "fn main() {}\n")]);
    let opts = OpenOpts {
        no_graft: true,
        ..OpenOpts::default()
    };
    let err = match open_target(&format!("code:{zip}"), &opts) {
        Err(e) => e,
        Ok(_) => panic!("must refuse"),
    };
    assert!(err.to_string().contains("code:"), "unexpected error: {err}");
}

/// A member the reading knows and refuses answers null, as the file
/// does (`text_dir.rs`), and the reason in `--diagnostics=info` names
/// the member, never the place its bytes were read in.
#[test]
fn an_unreadable_member_is_told_of_by_its_name() {
    let good = "<TEI xmlns=\"http://www.tei-c.org/ns/1.0\">\n<text><body>\n\
                <div type=\"chapter\"><head>The fence</head>\n\
                <p>Tom painted the fence.</p>\n<p>Ben watched.</p></div>\n\
                </body></text></TEI>";
    // an inline the importer does not take: `<sub>`
    let bad = "<TEI xmlns=\"http://www.tei-c.org/ns/1.0\">\n\
               <teiHeader><fileDesc><titleStmt><title>A letter</title></titleStmt></fileDesc>\
               </teiHeader>\n\
               <text><body><p>Dear friend, H<sub>2</sub>O.</p></body></text></TEI>";
    let [_, archives @ ..] = shelves("letters", &[("bad.xml", bad), ("good.xml", good)]);
    for archive in &archives {
        for level in ["text", "corpus", "lit"] {
            let mount = format!("{level}:{archive}");
            assert_eq!(qua(&["//paragraph @| count", &mount]), "2\n", "{mount}");
            assert_eq!(
                qua(&[r#"//*[:name = "bad.xml"] | %(::lemma)"#, &mount]),
                "%(lemma = null)\n",
                "{mount}"
            );
            let (ok, out, err) = qua_full(&["--diagnostics=info", "//paragraph @| count", &mount]);
            assert!(ok && out == "2\n", "{mount}: {out} {err}");
            assert!(
                err.contains("/bad.xml") && err.contains("answer null") && err.contains("sub"),
                "{mount}: {err}"
            );
            assert!(!err.contains("quarb-unpacked"), "{mount}: {err}");
        }
    }
}
