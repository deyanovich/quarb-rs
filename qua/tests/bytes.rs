//! The bytes kind (spec: Bytes; the user's ruling of 2026-12-03,
//! relayed by lang: "yes to bytes kind of value"). A blob cell of a
//! database, a file of a directory and a member of an archive that are
//! no text answer a bytes value: a run of octets with a length and
//! no textual form. Until 0.76.0 a blob answered the TEXT
//! "<blob 16 bytes>", on whose letters `sha256` and `base64` worked,
//! and a file that was no UTF-8 answered nothing.

use std::path::{Path, PathBuf};

/// A PNG's first bytes and four that are no UTF-8.
const FAUST: [u8; 16] = [
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, 0xFF, 0xFE, 0x00, 0x01,
];
const CANDIDE: [u8; 3] = [0xFF, 0xD8, 0xFF];
/// "Все счастливые семьи" in windows-1251.
const ANNA: [u8; 20] = [
    0xC2, 0xF1, 0xE5, 0x20, 0xF1, 0xF7, 0xE0, 0xF1, 0xF2, 0xEB, 0xE8, 0xE2, 0xFB, 0xE5, 0x20, 0xF1,
    0xE5, 0xEC, 0xFC, 0xE8,
];
const SEAL: [u8; 5] = [0, 1, 2, 255, 254];

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-bytes-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("shelf")).unwrap();
    let db = rusqlite::Connection::open(dir.join("covers.db")).unwrap();
    db.execute_batch("CREATE TABLE covers (id INTEGER PRIMARY KEY, title TEXT, image BLOB);")
        .unwrap();
    for (id, title, image) in [
        (1, "Faust", Some(&FAUST[..])),
        (2, "Candide", Some(&CANDIDE[..])),
        (3, "Émile", None),
        (4, "Anna Karenina", Some(&ANNA[..])),
    ] {
        db.execute(
            "INSERT INTO covers VALUES (?1, ?2, ?3)",
            rusqlite::params![id, title, image],
        )
        .unwrap();
    }
    drop(db);
    std::fs::write(dir.join("shelf/faust.txt"), "Habe nun, ach!\n").unwrap();
    std::fs::write(dir.join("shelf/seal.bin"), SEAL).unwrap();
    let mut anna = ANNA.to_vec();
    anna.push(b'\n');
    std::fs::write(dir.join("shelf/anna.txt"), anna).unwrap();
    // the same two files in a zip and in a gzipped tar
    {
        use std::io::Write as _;
        let mut z = zip::ZipWriter::new(std::fs::File::create(dir.join("shelf.zip")).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("faust.txt", o).unwrap();
        z.write_all(b"Habe nun, ach!\n").unwrap();
        z.start_file("seal.bin", o).unwrap();
        z.write_all(&SEAL).unwrap();
        z.finish().unwrap();
        let gz = flate2::write::GzEncoder::new(
            std::fs::File::create(dir.join("shelf.tar.gz")).unwrap(),
            flate2::Compression::default(),
        );
        let mut t = tar::Builder::new(gz);
        for (name, bytes) in [
            ("faust.txt", &b"Habe nun, ach!\n"[..]),
            ("seal.bin", &SEAL[..]),
        ] {
            let mut h = tar::Header::new_gnu();
            h.set_size(bytes.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            t.append_data(&mut h, name, bytes).unwrap();
        }
        t.into_inner().unwrap().finish().unwrap();
    }
    dir
}

/// `qua` over the operands: success, standard output, standard
/// error, each trimmed.
fn qua(dir: &Path, operands: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(operands)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    )
}

fn ok(dir: &Path, operands: &[&str]) -> String {
    let (ok, out, err) = qua(dir, operands);
    assert!(ok, "{operands:?}: {err}");
    assert_eq!(err, "", "{operands:?}");
    out
}

/// A blob prints as a placeholder that names its length, its type
/// is `bytes`, and the commands defined on octets take it.
#[test]
fn a_blob_is_a_bytes_value() {
    let d = fixture("blob");
    let db = "covers.db";
    assert_eq!(
        ok(&d, &["/covers/* | ::image", db]),
        "[bin 16_B]\n[bin 3_B]\nnull\n[bin 20_B]"
    );
    assert_eq!(
        ok(&d, &["/covers/* | ::image | type", db]),
        "bytes\nbytes\nnull\nbytes"
    );
    assert_eq!(ok(&d, &["/covers/* | ::image | bc", db]), "16\n3\nnull\n20");
    assert_eq!(
        ok(&d, &["/covers/1 | ::image | hex", db]),
        "89504e470d0a1a0a0000000dfffe0001"
    );
    assert_eq!(
        ok(&d, &["/covers/1 | ::image | base64", db]),
        "iVBORw0KGgoAAAAN//4AAQ=="
    );
    assert_eq!(
        ok(&d, &["/covers/1 | ::image | sha256", db]),
        "126abda47431bacbb65e7b6f66e08124817641d8626c6ec5bacc7a18f662f7e0"
    );
    // in a record and in a table it stays what it is
    assert_eq!(
        ok(&d, &["/covers/1 | %(::title; ::image)", db]),
        r#"%(title = "Faust"; image = [bin 16_B])"#
    );
    assert_eq!(
        ok(&d, &["/covers/* | % @| # | type", db]),
        r#"@("int"; "text"; "bytes")"#
    );
    // the interchange form is base64
    assert_eq!(
        ok(&d, &["--json", "/covers/2 | %(::title; ::image)", db]),
        r#"[{"title": "Candide", "image": "/9j/"}]"#
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Two bytes values are equal when their octets are, they are not
/// ordered, the empty one is falsy, and a test of a text passes
/// over them as it passes over a null.
#[test]
fn bytes_compare_by_their_octets_and_take_no_part_in_text_tests() {
    let d = fixture("compare");
    let db = "covers.db";
    assert_eq!(
        ok(&d, &["/covers/*[::image = ^/covers/2::image]::title", db]),
        "Candide"
    );
    assert_eq!(
        ok(
            &d,
            &["/covers/*[::image]::title", "--diagnostics=warning", db]
        ),
        "Faust\nCandide\nAnna Karenina"
    );
    for test in [
        "::image == \"PNG\"",
        "::image < \"x\"",
        "::image > 0",
        "::image = \"x\"",
    ] {
        assert_eq!(
            ok(
                &d,
                &[
                    &format!("/covers/*[{test}]::title"),
                    "--diagnostics=warning",
                    db
                ]
            ),
            "",
            "{test}"
        );
    }
    // The substring test: SQLite's `instr` searches a blob's bytes
    // and found "PNG" in the first cover, so the pushed plan
    // answered Faust where the scan answered nothing (so on
    // 0.76.0). A column declared a blob is the scan's.
    let (okay, out, err) = qua(&d, &["--info", "/covers/*[::image *= \"PNG\"]::title", db]);
    assert!(okay, "{err}");
    assert_eq!(out, "");
    assert!(
        err.contains(
            "info TYPE_NOT_PUSHED (query): the comparison on image would follow the column's \
             type where the scan follows the value; scanning"
        ),
        "{err}"
    );
    // a text column beside it is pushed as it was
    let (_, out, err) = qua(&d, &["--info", "/covers/*[::title *= \"Fau\"]::title", db]);
    assert_eq!(out, "Faust");
    assert!(err.contains("instr(covers.title, 'Fau') > 0"), "{err}");
    let _ = std::fs::remove_dir_all(&d);
}

/// A command that takes a text answers null for a bytes value, and
/// the run warns once for the command, counting them and naming the
/// remedy (NOT_TEXT; the user's ruling of 2026-12-03). A numeric
/// command does the same under its own warning. A walk over a
/// directory meets an image as a matter of course: it goes on.
#[test]
fn a_text_command_answers_null_for_bytes_and_names_decode() {
    let d = fixture("no-text");
    let (okay, out, err) = qua(&d, &["/covers/1 | ::image | upper", "covers.db"]);
    assert!(okay, "{err}");
    assert_eq!(out, "null");
    assert_eq!(
        err,
        "warning NOT_TEXT (pipeline): upper takes a text: 1 value is bytes ([bin 16_B]) and \
         answers null; decode it first: '| decode(utf-8) | upper'"
    );
    // one warning for the command, with the count
    let (okay, out, err) = qua(&d, &["/shelf/* | :: | lc", "."]);
    assert!(okay, "{err}");
    assert_eq!(out, "null\n1\nnull");
    assert_eq!(
        err,
        "warning NOT_TEXT (pipeline): lc takes a text: 2 values are bytes (the first: \
         [bin 21_B]) and answer null; decode them first: '| decode(utf-8) | lc'"
    );
    // a command that answers several results answers none for it,
    // as for a null
    let (okay, out, err) = qua(&d, &["/shelf/* | :: | lines", "."]);
    assert!(okay, "{err}");
    assert_eq!(out, "Habe nun, ach!");
    assert!(err.starts_with("warning NOT_TEXT (pipeline): lines takes a text: 2 values"));
    let (okay, out, err) = qua(&d, &["/covers/1 | ::image | round", "covers.db"]);
    assert!(okay, "{err}");
    assert_eq!(out, "null");
    assert_eq!(
        err,
        "warning NOT_NUMERIC (pipeline): round takes a number or a quantity: 1 value is of \
         another kind (bytes [bin 16_B]) and answers null"
    );
    // what takes a value of any kind takes it as it is
    assert_eq!(
        ok(
            &d,
            &["/covers/* | ::image | default(\"none\")", "covers.db"]
        ),
        "[bin 16_B]\n[bin 3_B]\nnone\n[bin 20_B]"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// No placeholder stands in a text a query assembles: `++` and an
/// interpolation answer null where a bytes value stands, and `join`
/// leaves it out, each under the same warning. A list takes one as
/// an item, as it takes any value.
#[test]
fn a_text_is_not_assembled_of_bytes() {
    let d = fixture("assembled");
    let db = "covers.db";
    for query in [
        "/covers/1 | \"x\" ++ ::image",
        "/covers/1 | ::image ++ \"x\"",
    ] {
        let (okay, out, err) = qua(&d, &[query, db]);
        assert!(okay, "{err}");
        assert_eq!(out, "null", "{query}");
        assert_eq!(
            err,
            "warning NOT_TEXT (pipeline): '++' takes a text: 1 value is bytes ([bin 16_B]) and \
             answers null; decode it first: '| decode(utf-8)'",
            "{query}"
        );
    }
    let (okay, out, err) = qua(&d, &["/covers/1 | \"cover: ${::image}\"", db]);
    assert!(okay, "{err}");
    assert_eq!(out, "null");
    assert_eq!(
        err,
        "warning NOT_TEXT (pipeline): '${…}' takes a text: 1 value is bytes ([bin 16_B]) and \
         answers null; decode it first: '| decode(utf-8)'"
    );
    assert_eq!(
        ok(&d, &["/covers/1 | \"cover: ${::title}\"", db]),
        "cover: Faust"
    );
    // join: the titles beside the images, the images left out
    let (okay, out, err) = qua(
        &d,
        &[
            "/covers/*[::id < 3] | @(::title; ::image) @| flatten @| join(\", \")",
            db,
        ],
    );
    assert!(okay, "{err}");
    assert_eq!(out, "Faust, Candide");
    assert_eq!(
        err,
        "warning NOT_TEXT (pipeline): join reads texts: 2 values are bytes (the first: \
         [bin 16_B]) and were left out; decode them first: '| decode(utf-8)'"
    );
    assert_eq!(
        ok(&d, &["/covers/1 | @(\"a\") ++ ::image", db]),
        "@(\"a\"; [bin 16_B])"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `decode` with a character encoding's name reads bytes as the text
/// they spell in it; with a reversible scheme it answers a text
/// where what it decodes is one, and bytes where it is not.
#[test]
fn decode_reads_bytes_and_answers_them() {
    let d = fixture("decode");
    assert_eq!(
        ok(
            &d,
            &["/covers/4 | ::image | decode(windows-1251)", "covers.db"]
        ),
        "Все счастливые семьи"
    );
    // the same octets spell no UTF-8
    assert_eq!(
        ok(&d, &["/covers/4 | ::image | decode(utf-8)", "covers.db"]),
        "null"
    );
    assert_eq!(ok(&d, &["= 'T2R5c3NleQ==' | decode(base64)"]), "Odyssey");
    assert_eq!(ok(&d, &["= '//8AAQ==' | decode(base64)"]), "[bin 4_B]");
    assert_eq!(ok(&d, &["= '//8AAQ==' | decode(base64) | hex"]), "ffff0001");
    // each encoding of bytes is the encoding of the same octets
    assert_eq!(
        ok(&d, &["= '//8AAQ==' | decode(base64) | base64"]),
        "//8AAQ=="
    );
    assert_eq!(ok(&d, &["= 'Odyssey' | decode(utf-8)"]), "Odyssey");
    let (okay, _, err) = qua(&d, &["= 'Odyssey' | decode(klingon)"]);
    assert!(!okay);
    assert_eq!(
        err,
        "error SYNTAX (query): parse error: decode: 'klingon' is not a decodable format \
         (base64, base64url, base32, crockford32, hex, json, yaml, toml, xml, provenance) and no \
         character encoding (utf-8, windows-1251, …) (at character 29)"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A file of a directory and a member of an archive that are no text
/// answer their bytes, and a walk that tests every file's text
/// passes over them.
#[test]
fn a_file_and_a_member_that_are_no_text_answer_bytes() {
    let d = fixture("files");
    assert_eq!(
        ok(
            &d,
            &["/shelf/* | %(:name; t = (:: | type); n = (:: | bc))", "."]
        ),
        "%(name = \"anna.txt\"; t = \"bytes\"; n = 21)\n\
         %(name = \"faust.txt\"; t = \"text\"; n = 15)\n\
         %(name = \"seal.bin\"; t = \"bytes\"; n = 5)"
    );
    assert_eq!(
        ok(&d, &["/shelf/*[:: *= \"ach\"] | :name", "."]),
        "faust.txt"
    );
    assert_eq!(
        ok(&d, &["/shelf/anna.txt | :: | decode(windows-1251)", "."]),
        "Все счастливые семьи"
    );
    for archive in ["shelf.zip", "shelf.tar.gz"] {
        assert_eq!(
            ok(&d, &["/* | %(:name; t = (:: | type))", archive]),
            "%(name = \"faust.txt\"; t = \"text\")\n%(name = \"seal.bin\"; t = \"bytes\")",
            "{archive}"
        );
        assert_eq!(
            ok(&d, &["/seal.bin | :: | hex", archive]),
            "000102fffe",
            "{archive}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// `file` takes bytes as it takes a text, and `--save` writes them
/// as they are: into a directory, an archive and a blob column. In
/// JSON the content is base64 and the record says so, which is what
/// reads it back.
#[test]
fn bytes_are_saved_as_they_are() {
    let d = fixture("save");
    assert_eq!(
        ok(&d, &["/shelf/seal.bin | :: | file(&:name)", "."]),
        r#"%(path = "seal.bin"; content = [bin 5_B])"#
    );
    let copy = "/shelf/* | :: | file(&:name)";
    let (okay, _, err) = qua(&d, &["--save", "out/", copy, "."]);
    assert!(okay, "{err}");
    assert_eq!(err, "saved 3 file(s) to out/");
    for name in ["anna.txt", "faust.txt", "seal.bin"] {
        assert_eq!(
            std::fs::read(d.join("out").join(name)).unwrap(),
            std::fs::read(d.join("shelf").join(name)).unwrap(),
            "{name}"
        );
    }
    // an archive, read back by the archive adapter
    let (okay, _, err) = qua(&d, &["--save", "out.zip", copy, "."]);
    assert!(okay, "{err}");
    assert_eq!(ok(&d, &["/seal.bin | :: | hex", "out.zip"]), "000102fffe");
    // JSON: base64 and the word for it, and back into files
    assert_eq!(
        ok(&d, &["--json", "/shelf/seal.bin | :: | file(&:name)", "."]),
        r#"[{"path": "seal.bin", "content": "AAEC//4=", "encoding": "base64"}]"#
    );
    let (okay, _, err) = qua(&d, &["--save", "records.json", copy, "."]);
    assert!(okay, "{err}");
    let (okay, _, err) = qua(
        &d,
        &[
            "--save",
            "again.tar",
            "/* | %(::path; ::content; ::encoding)",
            "records.json",
        ],
    );
    assert!(okay, "{err}");
    assert_eq!(ok(&d, &["/seal.bin | :: | hex", "again.tar"]), "000102fffe");
    assert_eq!(ok(&d, &["/faust.txt | ::", "again.tar"]), "Habe nun, ach!");
    // a table: a blob column, bytes again when read
    let (okay, _, err) = qua(
        &d,
        &[
            "--save",
            "back.db",
            "/covers/* | %(::title; ::image)",
            "covers.db",
        ],
    );
    assert!(okay, "{err}");
    assert_eq!(
        ok(&d, &["/result/* | ::image | type", "back.db"]),
        "bytes\nbytes\nnull\nbytes"
    );
    assert_eq!(ok(&d, &["/result/2 | ::image | hex", "back.db"]), "ffd8ff");
    let _ = std::fs::remove_dir_all(&d);
}
