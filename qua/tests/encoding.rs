//! The source boundary: `?encoding=`, a byte-order mark, the
//! declaration a format carries, strict UTF-8 — and the output
//! boundary, `@| encoding(LABEL)`.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-encoding-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("directory")).unwrap();
    let w = |p: &str, bytes: &[u8]| std::fs::write(dir.join(p), bytes).unwrap();
    // windows-1251, declared in the prologue.
    let xml = concat!(
        "<?xml version=\"1.0\" encoding=\"windows-1251\"?>\n",
        "<поэма><песнь n=\"1\">Гнев, богиня, воспой</песнь>",
        "<песнь n=\"2\">Сон</песнь></поэма>"
    );
    w("iliada.xml", &cp1251(xml));
    // KOI8-R, declared by a meta charset.
    let html = "<html><head><meta charset=\"koi8-r\"><title>Илиада</title></head>\
                <body><p>Гнев</p></body></html>";
    w("page.html", &koi8r(html));
    // KOI8-R, nothing declared: needs the option.
    w("koi.txt", &koi8r("Гнев, богиня, воспой.\n\nСон.\n"));
    // UTF-8 with a byte-order mark.
    let mut bom = vec![0xEF, 0xBB, 0xBF];
    bom.extend_from_slice(r#"{"title": "Илиада"}"#.as_bytes());
    w("bom.json", &bom);
    // UTF-8 with one malformed byte.
    w("bad.json", b"{\"title\": \"\xd0\x98\xd0\xbb\xff\xd0\xb0\"}");
    // A directory of the same, for grafting.
    w("directory/iliada.xml", &cp1251(xml));
    w("directory/page.html", &koi8r(html));
    w("directory/k.txt", &koi8r("Ахилл"));
    // One archive of the directory.
    let tar = std::process::Command::new("tar")
        .args(["czf", "ar.tar.gz", "-C", "directory", "."])
        .current_dir(&dir)
        .status()
        .unwrap();
    assert!(tar.success());
    dir
}

/// A few Cyrillic letters by hand: enough for the fixtures, no
/// dependency on the crate under test.
fn cp1251(s: &str) -> Vec<u8> {
    s.chars()
        .map(|c| match c as u32 {
            0x0410..=0x044F => (c as u32 - 0x0410 + 0xC0) as u8,
            0x0401 => 0xA8,
            0x0451 => 0xB8,
            n if n < 0x80 => n as u8,
            _ => panic!("not in the fixture alphabet: {c:?}"),
        })
        .collect()
}

fn koi8r(s: &str) -> Vec<u8> {
    const UPPER: &str = "ЮАБЦДЕФГХИЙКЛМНОПЯРСТУЖВЬЫЗШЭЩЧЪ";
    const LOWER: &str = "юабцдефгхийклмнопярстужвьызшэщчъ";
    s.chars()
        .map(|c| {
            if (c as u32) < 0x80 {
                return c as u8;
            }
            if let Some(i) = UPPER.chars().position(|u| u == c) {
                return 0xE0 + i as u8;
            }
            if let Some(i) = LOWER.chars().position(|l| l == c) {
                return 0xC0 + i as u8;
            }
            panic!("not in the fixture alphabet: {c:?}")
        })
        .collect()
}

/// A file of a directory is a text under the same rule as a member
/// of an archive and a file mounted alone (Readings, Source
/// Encoding: "The same step decodes every byte sequence an adapter
/// receives as text, whatever its container"): the mount's option, a
/// byte order mark, the format's declaration, UTF-8. A directory
/// asked UTF-8 alone, so a UTF-16 file with its mark was its bytes
/// and `?encoding=` changed nothing (the review of 2026-12-17,
/// adapters B2). A file that none of them makes a text stays its
/// bytes.
#[test]
fn a_file_of_a_directory_is_a_text_under_the_mounts_rule() {
    let dir = fixture("plain-directory");
    // UTF-16, little end first, with its mark
    let mut marked = vec![0xFF, 0xFE];
    marked.extend("Sing".encode_utf16().flat_map(u16::to_le_bytes));
    std::fs::write(dir.join("directory/marked.txt"), &marked).unwrap();
    std::fs::write(dir.join("directory/blob.bin"), [0u8, 159, 146, 150, 255]).unwrap();
    // the mark
    assert_eq!(text(&dir, &["/marked.txt | ::", "directory"]), "Sing");
    // the option
    assert_eq!(
        text(&dir, &["/k.txt | ::", "directory?encoding=koi8-r"]),
        "Ахилл"
    );
    // the format's own declaration
    assert_eq!(
        text(
            &dir,
            &[
                r#"/iliada.xml | :: | [$_ *= "Гнев, богиня"] @| count"#,
                "directory"
            ]
        ),
        "1"
    );
    // nothing said, and no UTF-8: the bytes, as before
    assert_eq!(
        text(&dir, &["/* | %(:name; kind = (:: | type))", "directory"]),
        "%(name = \"blob.bin\"; kind = \"bytes\")\n\
         %(name = \"iliada.xml\"; kind = \"text\")\n\
         %(name = \"k.txt\"; kind = \"bytes\")\n\
         %(name = \"marked.txt\"; kind = \"text\")\n\
         %(name = \"page.html\"; kind = \"text\")"
    );
    // a text can be held to a notation, where bytes could not
    let (_, err, ok) = qua(&dir, &["/marked.txt<json>", "directory"]);
    assert!(ok, "{err}");
    assert!(
        err.starts_with("warning NOT_IN_NOTATION (/marked.txt<json>): "),
        "{err}"
    );
}

fn qua(dir: &Path, args: &[&str]) -> (Vec<u8>, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.stdout,
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

fn text(dir: &Path, args: &[&str]) -> String {
    let (out, err, ok) = qua(dir, args);
    assert!(ok, "{args:?}: {err}");
    String::from_utf8(out).unwrap().trim().to_string()
}

#[test]
fn declarations_and_the_option_decide() {
    let dir = fixture("decide");
    // the XML prologue
    assert_eq!(
        text(&dir, &["//песнь | ::", "iliada.xml"]),
        "Гнев, богиня, воспой\nСон"
    );
    assert_eq!(text(&dir, &["^:::encoding", "iliada.xml"]), "windows-1251");
    assert_eq!(text(&dir, &["^:::replaced", "iliada.xml"]), "0");
    // the HTML meta charset
    assert_eq!(text(&dir, &["//title | ::", "page.html"]), "Илиада");
    assert_eq!(text(&dir, &["^:::encoding", "page.html"]), "KOI8-R");
    // the byte-order mark
    assert_eq!(text(&dir, &["/title::", "bom.json"]), "Илиада");
    assert_eq!(text(&dir, &["^:::encoding", "bom.json"]), "UTF-8");
    // the option, on a plain file and on a reader prefix
    assert_eq!(
        text(
            &dir,
            &["//paragraph | :: @| count", "text:koi.txt?encoding=koi8-r"]
        ),
        "2"
    );
    assert_eq!(
        text(&dir, &["^:::encoding", "koi.txt?encoding=KOI8-R"]),
        "KOI8-R"
    );
    // the option outranks the declaration
    assert_eq!(
        text(&dir, &["^:::encoding", "iliada.xml?encoding=koi8-r"]),
        "KOI8-R"
    );
}

#[test]
fn nothing_said_means_strict_utf8() {
    let dir = fixture("strict");
    let (_, err, ok) = qua(&dir, &["/ | ::", "text:koi.txt"]);
    assert!(!ok);
    assert!(err.contains("not valid UTF-8 at byte 0"), "{err}");
    assert!(err.contains("?encoding=LABEL"), "{err}");
    let (_, err, ok) = qua(&dir, &["/title::", "bad.json"]);
    assert!(!ok);
    assert!(err.contains("not valid UTF-8 at byte 15"), "{err}");
    // under a decided encoding the malformed byte is replaced and counted
    assert_eq!(
        text(&dir, &["/title::", "bad.json?encoding=utf-8"]),
        "Ил\u{FFFD}а"
    );
    assert_eq!(
        text(&dir, &["^:::replaced", "bad.json?encoding=utf-8"]),
        "1"
    );
    // an unknown label is refused at open
    let (_, err, ok) = qua(&dir, &["/title::", "bad.json?encoding=cp-nonesuch"]);
    assert!(!ok);
    assert!(err.contains("unknown encoding label"), "{err}");
}

#[test]
fn mounts_directories_and_archives_carry_the_rule() {
    let dir = fixture("layers");
    // each mount its own record
    assert_eq!(
        text(&dir, &["/a:::encoding", "a=iliada.xml", "b=page.html"]),
        "windows-1251"
    );
    assert_eq!(
        text(&dir, &["/b:::encoding", "a=iliada.xml", "b=page.html"]),
        "KOI8-R"
    );
    // a grafted directory: the leaf answers for the document it grafted
    assert_eq!(
        text(&dir, &["/iliada.xml:::encoding", "--graft", "directory"]),
        "windows-1251"
    );
    assert_eq!(
        text(&dir, &["/page.html//title | ::", "--graft", "directory"]),
        "Илиада"
    );
    // a plain leaf reads under the directory's option
    assert_eq!(
        text(
            &dir,
            &["/k.txt | ::", "--graft", "directory?encoding=koi8-r"]
        ),
        "Ахилл"
    );
    // archive members decode under the archive's rule
    assert_eq!(
        text(&dir, &["//iliada.xml:::encoding", "ar.tar.gz"]),
        "windows-1251"
    );
    assert_eq!(
        text(&dir, &["//iliada.xml//песнь | :: @| count", "ar.tar.gz"]),
        "2"
    );
    assert_eq!(
        text(&dir, &["//k.txt | ::", "ar.tar.gz?encoding=koi8-r"]),
        "Ахилл"
    );
    assert_eq!(
        text(&dir, &["//k.txt:::encoding", "ar.tar.gz?encoding=koi8-r"]),
        "KOI8-R"
    );
}

#[test]
fn the_output_boundary() {
    let dir = fixture("output");
    let (out, err, ok) = qua(
        &dir,
        &["//песнь | :: @| encoding(windows-1251)", "iliada.xml"],
    );
    assert!(ok, "{err}");
    assert_eq!(out, cp1251("Гнев, богиня, воспой\nСон\n"));
    // a serialization command before it, bytes as the encoding has them
    let (out, _, ok) = qua(
        &dir,
        &[
            "//песнь | %(n = ::n; t = ::) @| csv @| encoding(koi8-r)",
            "iliada.xml",
        ],
    );
    assert!(ok);
    assert_eq!(out, koi8r("n,t\n1,\"Гнев, богиня, воспой\"\n2,Сон\n"));
    // a character the encoding cannot represent refuses the whole output
    let (out, err, ok) = qua(
        &dir,
        &["//песнь | :: @| encoding(iso-8859-1)", "iliada.xml"],
    );
    assert!(!ok);
    assert!(out.is_empty());
    assert!(err.contains("cannot represent"), "{err}");
    // after @| json a character the encoding lacks becomes the
    // format's escape, and the file reads back
    let (out, err, ok) = qua(
        &dir,
        &[
            "//песнь | %(n = ::n; t = \"é\") @| jsonl @| encoding(koi8-r)",
            "iliada.xml",
        ],
    );
    assert!(ok, "{err}");
    assert!(
        out.windows(6).any(|w| w == b"\\u00e9"),
        "no escape in the bytes"
    );
    assert!(
        out.starts_with(b"{\"n\": \"1\", \"t\": \"\\u00e9\"}"),
        "{}",
        String::from_utf8_lossy(&out)
    );
    // after plain text the same character refuses
    let (_, err, ok) = qua(
        &dir,
        &[
            "//песнь | %(t = \"é\") @| csv @| encoding(koi8-r)",
            "iliada.xml",
        ],
    );
    assert!(!ok);
    assert!(err.contains("cannot represent"), "{err}");
    // anywhere but last is refused
    let (_, err, ok) = qua(
        &dir,
        &["//песнь | :: @| encoding(koi8-r) @| count", "iliada.xml"],
    );
    assert!(!ok);
    assert!(err.contains("stands last"), "{err}");
    // the example names the label that was written
    assert!(err.contains("@| encoding(koi8-r)'"), "{err}");
    // an unknown label is refused before anything runs
    let (_, err, ok) = qua(&dir, &["//песнь | :: @| encoding(nonesuch)", "iliada.xml"]);
    assert!(!ok);
    assert!(err.contains("unknown label"), "{err}");
}

/// A repository and a mailbox take the option as a file does. Both
/// crates take a decoding, and their arms passed the one in force,
/// but nothing took the option off the target: `git:repo?encoding=…`
/// went to git as the directory's name and was refused (found by
/// lang's review of the READMEs, 2026-12-05).
#[test]
fn a_repository_and_a_mailbox_take_the_option() {
    let dir = fixture("git-mail");
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .env("GIT_AUTHOR_NAME", "Ada")
            .env("GIT_AUTHOR_EMAIL", "ada@example.org")
            .env("GIT_COMMITTER_NAME", "Ada")
            .env("GIT_COMMITTER_EMAIL", "ada@example.org")
            .env("GIT_AUTHOR_DATE", "2020-01-01T00:00:00Z")
            .env("GIT_COMMITTER_DATE", "2020-01-01T00:00:00Z")
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("ru.txt"), cp1251("Гнев\n")).unwrap();
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "a cp1251 file"]);
    assert_eq!(
        text(&dir, &["/HEAD/ru.txt::", "git:repo?encoding=windows-1251"]),
        "Гнев"
    );
    // with nothing said the bytes are no text
    assert_eq!(text(&dir, &["/HEAD/ru.txt:: | type", "git:repo"]), "null");
    // the option alone: another is refused by its name
    let (_, err, ok) = qua(&dir, &["/HEAD::subject", "git:repo?graft"]);
    assert!(!ok);
    assert_eq!(
        err,
        "error SYNTAX (mount): parse error: unknown option 'graft' on git:repo: it takes \
         encoding= alone"
    );

    // a mailbox whose headers and body are Latin-1, with no charset said
    std::fs::write(
        dir.join("box.mbox"),
        b"From ada@example.org Mon Jan  5 09:00:00 2026\nFrom: ada@example.org\n\
          Subject: caf\xe9 at noon\nDate: Mon, 05 Jan 2026 09:00:00 +0000\n\nUn caf\xe9.\n",
    )
    .unwrap();
    assert_eq!(
        text(
            &dir,
            &[
                "/1 | %(::subject; body = ::)",
                "mail:box.mbox?encoding=latin1"
            ]
        ),
        "%(subject = \"café at noon\"; body = \"Un café.\")"
    );
    let (_, err, ok) = qua(&dir, &["/1::subject", "mail:box.mbox?encoding=nosuch"]);
    assert!(!ok);
    assert_eq!(
        err,
        "error SYNTAX (mount): parse error: unknown encoding label \"nosuch\""
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The root of a CSV file answers the encoding its read took, as the
/// root of any other file does. A CSV is streamed at any size, the
/// stream made no record of its read, and the root answered null.
#[test]
fn a_csv_file_says_the_encoding_its_read_took() {
    let dir = fixture("csv");
    std::fs::write(dir.join("ships.csv"), "leader,ships\nNestor,90\n").unwrap();
    std::fs::write(dir.join("allies.tsv"), "ally\tships\nSarpedon\t50\n").unwrap();
    std::fs::write(dir.join("ships.json"), r#"{"leader": "Nestor"}"#).unwrap();
    for target in ["ships.csv", "allies.tsv", "ships.json"] {
        assert_eq!(
            text(&dir, &["^ | %(:::encoding; :::replaced)", target]),
            "%(encoding = \"UTF-8\"; replaced = 0)",
            "{target}"
        );
    }
    assert_eq!(
        text(&dir, &["^:::encoding", "ships.csv?encoding=latin1"]),
        "windows-1252"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
