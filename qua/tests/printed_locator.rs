//! A node prints as its source and its path (the user's ruling of
//! 2026-12-05, AS110): the locator the tool prints for a node and the
//! address its provenance answers are one thing, on every mount, a
//! directory's too, and nothing of the machine's directories is in
//! either. Until 0.78 a node under a directory printed as the mount's
//! name followed by the file's absolute path, and its provenance
//! named the file as the source.
//!
//! Each family is mounted alone (the apex), under a name, and inside
//! a directory with the graft on. For every node the printed locator is
//! held against the locator of its provenance string.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-printed-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("shelf/epic")).unwrap();
    std::fs::write(
        dir.join("shelf/books.csv"),
        "title,genre\nThe Iliad,epic\nThe Odyssey,epic\nThe Aeneid,epic\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("shelf/epic/notes.json"),
        r#"{"rooms":[{"n":1},{"n":2}],"keeper":{"name":"Hypatia"}}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("shelf/epic/scrolls.xml"),
        "<shelf><scroll>Iliad</scroll><scroll>Odyssey</scroll><codex>Aeneid</codex></shelf>",
    )
    .unwrap();
    std::fs::write(
        dir.join("shelf/epic/fleet.yaml"),
        "ships:\n  - name: Argo\n  - name: Paralus\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("shelf/epic/iliad.txt"),
        "Sing, goddess, the wrath of Achilles.\n",
    )
    .unwrap();
    dir
}

/// Standard output's lines, with nothing on standard error.
fn qua(dir: &Path, args: &[&str]) -> Vec<String> {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .arg("--reproducible")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{args:?}: {err}");
    assert_eq!(err, "", "{args:?}");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .collect()
}

/// The results of a run that prints a provenance layer under each:
/// the lines of the layer, which stand indented, left out.
fn results(lines: Vec<String>) -> Vec<String> {
    lines
        .into_iter()
        .filter(|line| !line.starts_with("    "))
        .collect()
}

/// The place of a provenance string: what stands after the `?`, the
/// source's name, a colon and the path, up to the instant or the
/// identifier.
fn place_in(line: &str) -> &str {
    let rest = line.strip_prefix('?').unwrap_or(line);
    let end = rest.find(['@', '#']).unwrap_or(rest.len());
    &rest[..end]
}

/// The place that a provenance string writes for a node the tool
/// prints as `printed` (spec: Data Provenance): the source's name, a
/// colon and the node's path under the source. A source mounted
/// alone (`alone`, its mount string) prints the path, and is named
/// as it would be beside others. Under named mounts the first step
/// of the printed locator is the mount's name, whose own root has the
/// path `/`.
fn place_of(printed: &str, alone: Option<&str>) -> String {
    match alone {
        Some(mount) => format!("{}:{printed}", quarb::target::source_name(mount)),
        None => {
            let rest = printed.strip_prefix('/').expect("a locator");
            match rest.find('/') {
                Some(at) => format!("{}:{}", &rest[..at], &rest[at..]),
                None => format!("{rest}:/"),
            }
        }
    }
}

/// Every node of the mount: printed, by its provenance, and as a
/// reference held in a value (spec: Node references, "it prints as
/// the node's locator, its source and path").
fn held(dir: &Path, mounts: &[&str], graft: bool) {
    let mut printed = vec!["//*"];
    let mut lines = vec!["//*:provenance"];
    let mut references = vec!["//* | %(me = $$_)"];
    if graft {
        printed.insert(0, "--graft");
        lines.insert(0, "--graft");
        references.insert(0, "--graft");
    }
    printed.extend_from_slice(mounts);
    lines.extend_from_slice(mounts);
    references.extend_from_slice(mounts);
    let printed = qua(dir, &printed);
    let lines = qua(dir, &lines);
    let references = qua(dir, &references);
    assert!(!printed.is_empty(), "{mounts:?}: no node");
    assert_eq!(printed.len(), lines.len(), "{mounts:?}");
    assert_eq!(printed.len(), references.len(), "{mounts:?}");
    // (one source with no name written is mounted alone)
    let alone = match mounts {
        [one] if !one.contains('=') => Some(*one),
        _ => None,
    };
    for ((p, l), r) in printed.iter().zip(&lines).zip(&references) {
        assert_eq!(
            place_of(p, alone),
            place_in(l),
            "{mounts:?}: printed {p}, provenance {l}"
        );
        assert_eq!(
            &format!("%(me = {p})"),
            r,
            "{mounts:?}: printed {p}, the reference {r}"
        );
    }
}

/// The syntax level and a kaiv file print a node's path as every
/// mount does (the user's rulings of 2026-12-07, AS113 and AS114):
/// the syntax level printed a chain of `kind:start-line`, and a kaiv
/// file its namepath, `/@hosts/0::name`, for a field's leaf. The line
/// a node of source starts at is read at `:::start-line`.
#[test]
fn the_syntax_level_and_a_kaiv_file_print_the_path() {
    let d = fixture("levels");
    std::fs::write(
        d.join("hosts.daiv"),
        ".!daiv\n!str'/@hosts/0::name=web-01\n!int'/@hosts/0::ram_gb=64\n",
    )
    .unwrap();
    std::fs::write(
        d.join("lexer.rs"),
        "// the lexer\n// of the shelf\nfn scan() {}\n",
    )
    .unwrap();
    // every node: printed, by its provenance string and as a reference.
    // In the line a name that holds one of the line's marks stands in
    // quotes (the user's ruling of 2026-12-07, AS125): a kaiv table's
    // name begins with `@`, which is also the line's mark before an
    // instant. The printed node and the path are as a query writes
    // them, `/@hosts`. After the place the line bears the node's
    // ancestry digest where the run asks for it (spec: Digests), as
    // `:ancestry-digest` answers it, after `**`.
    for mount in ["hosts.daiv", "h=hosts.daiv", "lexer.rs", "l=lexer.rs"] {
        let alone = (!mount.contains('=')).then_some(mount);
        let printed = qua(&d, &["//*", mount]);
        // (a digest's switch asks for a provenance layer of digests
        // under each result too: the results alone are held here)
        let lines = results(qua(&d, &["--ancestry-digest", "//*:provenance", mount]));
        let digests = qua(&d, &["//*:ancestry-digest", mount]);
        let paths = qua(&d, &["//*:path", mount]);
        let references = qua(&d, &["//* | %(me = $$_)", mount]);
        assert!(!printed.is_empty(), "{mount}: no node");
        assert_eq!(printed.len(), lines.len(), "{mount}");
        assert_eq!(printed.len(), digests.len(), "{mount}");
        assert_eq!(printed.len(), references.len(), "{mount}");
        for ((((p, l), r), path), digest) in printed
            .iter()
            .zip(&lines)
            .zip(&references)
            .zip(&paths)
            .zip(&digests)
        {
            assert_eq!(digest.len(), 64, "{mount}: {digest}");
            assert_eq!(
                &format!(
                    "?{}**{digest}",
                    place_of(p, alone).replace("/@hosts", "/\"@hosts\"")
                ),
                l,
                "{mount}"
            );
            assert_eq!(&format!("%(me = {p})"), r, "{mount}");
            // (the mount's own node prints its name and is the root
            // of its path)
            assert!(
                path == "/" || p.ends_with(path.as_str()),
                "{mount}: {p} and {path}"
            );
        }
    }
    assert_eq!(
        qua(&d, &["/@hosts/0/name:provenance", "hosts.daiv"]),
        ["?hosts:/\"@hosts\"/0/name"]
    );
    assert_eq!(
        qua(&d, &["/@hosts/0/name:path", "hosts.daiv"]),
        ["/@hosts/0/name"]
    );
    // under the layer, and with an instant after the name: one `@`
    // outside quotes, the line's own
    assert_eq!(
        qua(&d, &["--prov", "/@hosts/0 | %(n = ::name)", "hosts.daiv"]),
        ["%(n = \"web-01\")", "    n  hosts:/\"@hosts\"/0::name"]
    );
    let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    std::fs::File::options()
        .write(true)
        .open(d.join("hosts.daiv"))
        .unwrap()
        .set_modified(at)
        .unwrap();
    let stamped = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(&d)
        .args(["/h/@hosts/0/name:provenance", "h=hosts.daiv"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&stamped.stdout).trim(),
        "?h:/\"@hosts\"/0/name@2001-09-09T01:46:40Z"
    );
    // the forms themselves
    assert_eq!(
        qua(&d, &["//*", "hosts.daiv"]),
        ["/@hosts", "/@hosts/0", "/@hosts/0/name", "/@hosts/0/ram_gb"]
    );
    assert_eq!(
        qua(&d, &["//line_comment", "lexer.rs"]),
        ["/line_comment[1]", "/line_comment[2]"]
    );
    assert_eq!(
        qua(&d, &["//line_comment:::start-line", "lexer.rs"]),
        ["1", "2"]
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_file_at_the_apex_and_under_a_name() {
    let d = fixture("file");
    for file in [
        "shelf/books.csv",
        "shelf/epic/notes.json",
        "shelf/epic/scrolls.xml",
        "shelf/epic/fleet.yaml",
    ] {
        held(&d, &[file], false);
        let named = format!("lib={file}");
        held(&d, &[&named], false);
    }
    // the forms themselves, once
    assert_eq!(qua(&d, &["/row[2]", "shelf/books.csv"]), ["/row[2]"]);
    assert_eq!(
        qua(&d, &["/lib/row[2]:provenance", "lib=shelf/books.csv"]),
        ["?lib:/row[2]"]
    );
    assert_eq!(
        qua(&d, &["//scroll", "lib=shelf/epic/scrolls.xml"]),
        ["/lib/shelf/scroll[1]", "/lib/shelf/scroll[2]"]
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_directory_prints_the_path_under_the_mount() {
    let d = fixture("directory");
    // the files, with no graft: no directory of the machine
    assert_eq!(
        qua(&d, &["/epic/*", "shelf"]),
        [
            "/epic/fleet.yaml",
            "/epic/iliad.txt",
            "/epic/notes.json",
            "/epic/scrolls.xml"
        ]
    );
    held(&d, &["shelf"], false);
    held(&d, &["s=shelf"], false);
    // into the files: `!` where the path enters a grafted document
    assert_eq!(
        qua(&d, &["--graft", "//n", "s=shelf"]),
        [
            "/s/epic/notes.json!/rooms/1/n",
            "/s/epic/notes.json!/rooms/2/n"
        ]
    );
    assert_eq!(
        qua(&d, &["--graft", "//n:path", "s=shelf"]),
        ["/epic/notes.json!/rooms/1/n", "/epic/notes.json!/rooms/2/n"]
    );
    assert_eq!(qua(&d, &["--graft", "//n:source", "s=shelf"]), ["s", "s"]);
    held(&d, &["shelf"], true);
    held(&d, &["s=shelf"], true);
    // two mounts beside each other
    held(&d, &["s=shelf", "b=shelf/books.csv"], true);
    let _ = std::fs::remove_dir_all(&d);
}

/// At the apex a file's instant is its modification time, the
/// ladder's second rung, as under a name: until 0.78 it was the
/// moment of reading.
#[test]
fn a_file_at_the_apex_answers_its_modification_time() {
    let d = fixture("apex");
    let run = |args: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
            .env("QUARB_LOCALE", "C")
            .current_dir(&d)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let apex = run(&["/row[1]:%provenance", "shelf/books.csv"]);
    let named = run(&["/lib/row[1]:%provenance", "lib=shelf/books.csv"]);
    assert!(apex.contains(r#"instant-from = "source""#), "{apex}");
    assert!(named.contains(r#"instant-from = "source""#), "{named}");
    assert_eq!(
        run(&["/row[1]:instant", "shelf/books.csv"]),
        run(&["/lib/row[1]:instant", "lib=shelf/books.csv"])
    );
    // (the file's own time, as the directory above it answers it)
    assert_eq!(
        run(&["/row[1]:instant", "shelf/books.csv"]),
        run(&["/books.csv:::modified", "shelf"])
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A name a bare step does not spell is printed in quotes, as the
/// path has it, so the printed locator reads as a query: a JSON key
/// with a space, an XML name with a prefix, an archive's entry with a
/// bracket, a table's key with a space. Until 0.78 the printed
/// locator held the name as the source has it (`/shelf name/a b`).
#[test]
fn a_name_no_bare_step_spells_is_printed_in_quotes() {
    use std::io::Write;
    let d = fixture("names");
    std::fs::write(
        d.join("odd.json"),
        r#"{"shelf name":{"a b":1,"plain":2},"x:y":[3]}"#,
    )
    .unwrap();
    std::fs::write(
        d.join("odd.xml"),
        r#"<r xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Iliad</dc:title><dc:title>Odyssey</dc:title></r>"#,
    )
    .unwrap();
    {
        let mut z = zip::ZipWriter::new(std::fs::File::create(d.join("odd.zip")).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("[Content_Types].json", o).unwrap();
        z.write_all(br#"{"types":[1,2]}"#).unwrap();
        z.start_file("east room/notes.json", o).unwrap();
        z.write_all(br#"{"keeper":"Hypatia"}"#).unwrap();
        z.finish().unwrap();
    }
    {
        let db = rusqlite::Connection::open(d.join("odd.db")).unwrap();
        db.execute_batch(
            "CREATE TABLE \"reading room\" (name TEXT PRIMARY KEY, seats INTEGER);
             INSERT INTO \"reading room\" VALUES ('east wing', 12), ('west', 8);",
        )
        .unwrap();
    }
    assert_eq!(
        qua(&d, &["//*", "odd.json"]),
        [
            r#"/"shelf name""#,
            r#"/"shelf name"/"a b""#,
            r#"/"shelf name"/plain"#,
            r#"/"x:y""#,
            r#"/"x:y"/1"#,
        ]
    );
    assert_eq!(
        qua(&d, &["//*", "odd.xml"]),
        [r#"/r"#, r#"/r/"dc:title"[1]"#, r#"/r/"dc:title"[2]"#]
    );
    // each printed locator is a query that finds its node again
    for (file, graft) in [("odd.json", false), ("odd.xml", false), ("odd.zip", true)] {
        let mut all = vec!["//*", file];
        if graft {
            all.insert(0, "--graft");
        }
        for printed in qua(&d, &all) {
            // (the `!` of a grafted document is no step of a query:
            // spec, Data Provenance)
            let asked = printed.replace('!', "");
            let mut one = vec![asked.as_str(), file];
            if graft {
                one.insert(0, "--graft");
            }
            assert_eq!(qua(&d, &one), [printed.clone()], "{file}: {printed}");
        }
        held(&d, &[file], graft);
        let named = format!("o={file}");
        held(&d, &[&named], graft);
    }
    assert_eq!(
        qua(&d, &["/*/*", "odd.db"]),
        [r#"/"reading room"/"east wing""#, r#"/"reading room"/west"#]
    );
    held(&d, &["odd.db"], false);
    held(&d, &["o=odd.db"], false);
    let _ = std::fs::remove_dir_all(&d);
}

/// A PDF from numbered object bodies (1-based, contiguous), with its
/// xref table and trailer.
fn pdf(objects: &[&str]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", i + 1).into_bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n", objects.len() + 1).into_bytes());
    out.extend(b"0000000000 65535 f \n");
    for off in offsets {
        out.extend(format!("{off:010} 00000 n \n").into_bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF",
            objects.len() + 1
        )
        .into_bytes(),
    );
    out
}

fn stream(body: &str) -> String {
    format!(
        "<< /Length {} >>\nstream\n{body}\nendstream",
        body.len() + 1
    )
}

/// Every node of a mount at the apex prints as its path answers
/// (spec: Data Provenance, "A node prints as this locator on every
/// mount"), and the printed line, read as a query, finds that node
/// and no other. `flags` stand before the query. (The `!` of a
/// grafted document is no step of a query.)
fn printed_is_the_path(dir: &Path, flags: &[&str], mount: &str) -> Vec<String> {
    let with = |query: &str| {
        let mut args = flags.to_vec();
        args.extend_from_slice(&[query, mount]);
        qua(dir, &args)
    };
    let printed = with("//*");
    assert!(!printed.is_empty(), "{flags:?} {mount}: no node");
    assert_eq!(printed, with("//* | :path"), "{flags:?} {mount}");
    for line in printed.iter().filter(|line| !line.contains('!')) {
        assert_eq!(with(line), [line.clone()], "{flags:?} {mount}: {line}");
    }
    printed
}

/// The adapters that wrote a node's locator by a writer of their own
/// print the node's path (the review of 2026-12-17, the adapters'
/// finding W2 and its test G2). HTML wrote a tag bare where a step
/// does not spell it, `/html/body/div/svg:rect`; the streamed read of
/// an XML file the same, `/lib/dc:book[1]`; a maildir a message's file
/// name bare, with its commas; a lone CSV row and a lone line were
/// `/row[1]` and `/line[1]`, where the path of each is `/row` and
/// `/line`; an archive printed two entries of one name as one, `/d`
/// and `/d`. Each of those lines named no node, or two.
#[test]
fn every_adapter_prints_the_path() {
    use std::io::Write;
    let d = fixture("strays");
    std::fs::write(
        d.join("odd.html"),
        "<!DOCTYPE html><html><body><p>Iliad</p><p>Odyssey</p>\
         <div><my-el>x</my-el><svg:rect xmlns:svg=\"x\"/></div></body></html>",
    )
    .unwrap();
    std::fs::write(
        d.join("shelf.xml"),
        "<lib xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\
         <dc:book n=\"1\"><t>Iliad</t></dc:book>\
         <dc:book n=\"2\"><t>Odyssey</t><t>Telemachy</t></dc:book><one/></lib>",
    )
    .unwrap();
    std::fs::write(d.join("one.csv"), "title,genre\nThe Iliad,epic\n").unwrap();
    std::fs::write(d.join("one.txt"), "Sing, goddess.\n").unwrap();
    std::fs::write(d.join("three.txt"), "Sing,\ngoddess,\nthe wrath.\n").unwrap();
    for sub in ["cur", "new", "tmp"] {
        std::fs::create_dir_all(d.join("post").join(sub)).unwrap();
    }
    std::fs::write(
        d.join("post/cur/1700000000.M1P2.host,S=1234,W=1250:2,S"),
        "From: homer@example.org\nSubject: Iliad\nMessage-ID: <i1@example.org>\n\nSing.\n",
    )
    .unwrap();
    std::fs::write(
        d.join("post/new/1700000009.a b.host"),
        "From: dante@example.org\nSubject: Commedia\n\nNel mezzo.\n",
    )
    .unwrap();
    {
        // a member named as a directory that a member stands under:
        // one node, the file with that member its child (they were a
        // directory and a file of one name, `/d[1]` and `/d[2]`,
        // until the review of 2026-12-17, adapters W9)
        let mut z = zip::ZipWriter::new(std::fs::File::create(d.join("twins.zip")).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("d/y.json", o).unwrap();
        z.write_all(br#"{"k":1}"#).unwrap();
        z.start_file("d", o).unwrap();
        z.write_all(b"a file named as the directory is").unwrap();
        z.start_file("east room/notes.json", o).unwrap();
        z.write_all(br#"{"keeper":"Hypatia"}"#).unwrap();
        z.finish().unwrap();
    }

    let html = printed_is_the_path(&d, &[], "odd.html");
    assert_eq!(html.last().unwrap(), r#"/html/body/div/"svg:rect""#);
    assert!(html.contains(&"/html/body/p[2]".to_string()), "{html:?}");

    let whole = printed_is_the_path(&d, &[], "shelf.xml");
    assert_eq!(
        whole,
        [
            "/lib",
            r#"/lib/"dc:book"[1]"#,
            r#"/lib/"dc:book"[1]/t"#,
            r#"/lib/"dc:book"[2]"#,
            r#"/lib/"dc:book"[2]/t[1]"#,
            r#"/lib/"dc:book"[2]/t[2]"#,
            "/lib/one",
        ]
    );
    assert_eq!(printed_is_the_path(&d, &["--stream"], "shelf.xml"), whole);

    for flags in [&[][..], &["--no-stream"][..]] {
        assert_eq!(
            printed_is_the_path(&d, flags, "one.csv"),
            ["/row"],
            "{flags:?}"
        );
        assert_eq!(
            printed_is_the_path(&d, flags, "shelf/books.csv"),
            ["/row[1]", "/row[2]", "/row[3]"],
            "{flags:?}"
        );
    }
    assert_eq!(printed_is_the_path(&d, &[], "lines:one.txt"), ["/line"]);
    assert_eq!(
        printed_is_the_path(&d, &[], "lines:three.txt"),
        ["/line[1]", "/line[2]", "/line[3]"]
    );

    let post = printed_is_the_path(&d, &[], "mail:post");
    assert!(
        post.contains(&r#"/"1700000000.M1P2.host,S=1234,W=1250""#.to_string()),
        "{post:?}"
    );
    assert!(
        post.contains(&r#"/"1700000009.a b.host""#.to_string()),
        "{post:?}"
    );

    let twins = printed_is_the_path(&d, &[], "twins.zip");
    assert_eq!(
        twins,
        [
            "/d",
            "/d/y.json",
            "/d/y.json!/k",
            r#"/"east room""#,
            r#"/"east room"/notes.json"#,
            r#"/"east room"/notes.json!/keeper"#,
        ]
    );

    // under a name each is the mount's name and the path
    for mount in [
        "odd.html",
        "shelf.xml",
        "one.csv",
        "lines:one.txt",
        "lines:three.txt",
        "mail:post",
        "twins.zip",
    ] {
        held(&d, &[mount], false);
        let named = format!("m={mount}");
        held(&d, &[&named], false);
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// The document a step grafts from a named property is located
/// through its node (spec: Grafting, "its root is located by that
/// name, `/row[1]/meta`, and the nodes within it through the notation
/// boundary, `/row[1]/meta!/geo/city`"), in what prints, in the
/// node's path and in its provenance. The path answered the place
/// inside the document alone, `/geo/city`, the same for every row,
/// and the root printed `/row[1]/meta!/` (the review of 2026-12-17,
/// fix F19).
#[test]
fn a_property_grafted_by_a_step_is_located_through_its_node() {
    let d = fixture("property-graft");
    std::fs::write(
        d.join("works.csv"),
        "title,meta\n\
         The Iliad,\"{\"\"geo\"\":{\"\"city\"\":\"\"Troy\"\"}}\"\n\
         The Odyssey,\"{\"\"geo\"\":{\"\"city\"\":\"\"Ithaca\"\"}}\"\n",
    )
    .unwrap();
    let cities = ["/row[1]/meta!/geo/city", "/row[2]/meta!/geo/city"];
    assert_eq!(qua(&d, &["/row/meta<json>/geo/city", "works.csv"]), cities);
    assert_eq!(
        qua(&d, &["/row/meta<json>/geo/city | :path", "works.csv"]),
        cities
    );
    assert_eq!(
        qua(&d, &["/row/meta<json>/geo/city | :provenance", "works.csv"]),
        [
            "?works:/row[1]/meta!/geo/city",
            "?works:/row[2]/meta!/geo/city"
        ]
    );
    // the document's root, by the property's name
    let roots = ["/row[1]/meta", "/row[2]/meta"];
    assert_eq!(qua(&d, &["/row/meta<json>", "works.csv"]), roots);
    assert_eq!(qua(&d, &["/row/meta<json> | :path", "works.csv"]), roots);
    // and the way up from a node within
    assert_eq!(
        qua(
            &d,
            &["/row[1]/meta<json>/geo/city | \\\\* | :path", "works.csv"]
        ),
        ["/row[1]/meta!/geo", "/row[1]/meta", "/row[1]", "/"]
    );
    // under a name: the path under the mount, the locator with it
    assert_eq!(
        qua(
            &d,
            &[
                "/lib/row[2]/meta<json>/geo/city | %(here = $$_; p = :path; v = :provenance)",
                "lib=works.csv"
            ]
        ),
        [
            r#"%(here = /lib/row[2]/meta!/geo/city; p = "/row[2]/meta!/geo/city"; v = "?lib:/row[2]/meta!/geo/city")"#
        ]
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Every printed locator of the mount, typed again as a query, finds
/// its node and no other (spec: Provenance of a Value, "the locator
/// read as a query finds that node again").
fn found_again(dir: &Path, mount: &str) {
    for printed in qua(dir, &["//*", mount]) {
        assert_eq!(
            qua(dir, &[printed.as_str(), mount]),
            [printed.clone()],
            "{mount}: {printed}"
        );
    }
}

/// A document of pages prints a node as its path (spec: Provenance of
/// a Value, "No source prints a node otherwise: what a source knows
/// of a node beside its path … is read by a key"). Until 0.78 a PDF
/// and a DjVu through `text:` printed labels of their own, `p1:y700`
/// for a line, `section 'The Iliad'`, `page 1`, `p1:column@94,2`, and
/// under a mount's name the label stood against the name, `/mpage 1`;
/// a PDF's own model printed an object's number after its name,
/// `/objects/page(4 0)`. The path the provenance of a line answered
/// had no ordinal, so the two lines of a section were one address:
/// these readings hold the document in memory and list a node's
/// siblings as every document does. (An OFD is held in tests/ofd.rs,
/// beside its package.)
#[test]
fn a_document_of_pages_prints_the_path() {
    let d = fixture("pages");
    let first = stream(
        "BT /F1 12 Tf 1 0 0 1 72 760 Tm (Homer) Tj \
         1 0 0 1 72 700 Tm (Sing, goddess, the wrath of Achilles.) Tj ET",
    );
    let second = stream(
        "BT /F1 12 Tf 1 0 0 1 72 700 Tm (The priest Chryses came to the ships.) Tj \
         1 0 0 1 72 680 Tm (Agamemnon sent him away.) Tj ET",
    );
    std::fs::write(
        d.join("iliad.pdf"),
        pdf(&[
            "<< /Type /Catalog /Pages 2 0 R /Outlines 8 0 R >>",
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 5 0 R \
             /Resources << /Font << /F1 7 0 R >> >> >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 6 0 R \
             /Resources << /Font << /F1 7 0 R >> >> >>",
            &first,
            &second,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
            "<< /Type /Outlines /First 9 0 R /Last 9 0 R >>",
            "<< /Title (The Iliad) /Parent 8 0 R /Dest [3 0 R /XYZ 0 720 0] \
             /First 10 0 R /Last 10 0 R >>",
            "<< /Title (Book I) /Parent 9 0 R /Dest [4 0 R /XYZ 0 720 0] >>",
        ]),
    )
    .unwrap();
    std::fs::write(
        d.join("onegin.djvu"),
        include_bytes!("fixtures/onegin.djvu"),
    )
    .unwrap();

    // a PDF through the text model
    assert_eq!(
        qua(&d, &["//*", "text:iliad.pdf"]),
        [
            "/line",
            "/section",
            "/section/line",
            "/section/section",
            "/section/section/line[1]",
            "/section/section/line[2]",
        ]
    );
    assert_eq!(
        qua(&d, &["//line:provenance", "b=text:iliad.pdf"]),
        [
            "?b:/line",
            "?b:/section/line",
            "?b:/section/section/line[1]",
            "?b:/section/section/line[2]",
        ]
    );
    // the page and the place of a line are read by their keys
    assert_eq!(
        qua(
            &d,
            &[
                "/section/section/line[2] | %(:::page; :::x; :::y)",
                "text:iliad.pdf"
            ]
        ),
        ["%(page = 2; x = 72_pt; y = 680_pt)"]
    );

    // a PDF's own model: an object's number is its property
    assert_eq!(
        qua(&d, &["/objects/page", "iliad.pdf"]),
        ["/objects/page[1]", "/objects/page[2]"]
    );
    assert_eq!(
        qua(&d, &["/objects/page[2] | %(me = $$_; ::id)", "iliad.pdf"]),
        [r#"%(me = /objects/page[2]; id = "4 0")"#]
    );
    assert_eq!(
        qua(
            &d,
            &["/p/objects/page[2]/Resources:provenance", "p=iliad.pdf"]
        ),
        ["?p:/objects/page[2]/Resources"]
    );

    // a DjVu through the text model
    assert_eq!(
        qua(&d, &["//*", "text:onegin.djvu"])[..8],
        [
            "/section[1]",
            "/section[1]/page",
            "/section[1]/page/column",
            "/section[1]/page/column/paragraph[1]",
            "/section[1]/page/column/paragraph[1]/line",
            "/section[1]/page/column/paragraph[2]",
            "/section[1]/page/column/paragraph[2]/line[1]",
            "/section[1]/page/column/paragraph[2]/line[2]",
        ]
    );
    assert_eq!(
        qua(
            &d,
            &[
                "/section[1]/page/column | %(:::page; :::x; :::y)",
                "text:onegin.djvu"
            ]
        ),
        ["%(page = 1; x = 50; y = 50)"]
    );

    for mount in ["text:iliad.pdf", "iliad.pdf", "text:onegin.djvu"] {
        found_again(&d, mount);
        held(&d, &[mount], false);
        let named = format!("m={mount}");
        held(&d, &[&named], false);
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// A node inside a page of a site has an address of its own (spec:
/// Provenance of a Value, the path "with its ordinal among the
/// siblings of that name wherever the name repeats", and `!` "where
/// the path enters a grafted document"). Until 0.78 the web level
/// printed `…/iliad.html!/section/paragraph[2]` while the provenance
/// line and a reference of that node said
/// `…/iliad.html/section/paragraph`, with neither the `!` nor the
/// ordinal, so the two paragraphs of a section answered one address;
/// and a page whose name no bare step spells printed without the
/// quotes its path has.
#[test]
fn a_node_inside_a_page_has_its_own_address() {
    let d = fixture("site");
    std::fs::create_dir_all(d.join("site")).unwrap();
    std::fs::write(
        d.join("site/iliad.html"),
        "<html><head><title>The Iliad</title></head><body><h1>The Iliad</h1>\
         <p>Sing, goddess, the wrath of Achilles.</p>\
         <p>See <a href=\"odyssey notes.html\">the Odyssey</a>.</p></body></html>\n",
    )
    .unwrap();
    std::fs::write(
        d.join("site/odyssey notes.html"),
        "<html><head><title>The Odyssey</title></head><body><h1>The Odyssey</h1>\
         <p>Tell me, Muse, of the man of many ways.</p></body></html>\n",
    )
    .unwrap();
    let mut printed = qua(&d, &["//*", "web:site"]);
    printed.sort();
    assert_eq!(
        printed,
        [
            "/sites",
            "/sites/localhost",
            "/sites/localhost/categories",
            "/sites/localhost/pages",
            r#"/sites/localhost/pages/"odyssey notes.html""#,
            r#"/sites/localhost/pages/"odyssey notes.html"!/section"#,
            r#"/sites/localhost/pages/"odyssey notes.html"!/section/paragraph"#,
            "/sites/localhost/pages/iliad.html",
            "/sites/localhost/pages/iliad.html!/section",
            "/sites/localhost/pages/iliad.html!/section/paragraph[1]",
            "/sites/localhost/pages/iliad.html!/section/paragraph[2]",
            "/sites/localhost/pages/iliad.html!/section/paragraph[2]/ref",
            "/sites/localhost/tags",
        ]
    );
    // Where the run asks for it each line bears the ancestry digest of
    // its node after `**` (spec: Digests), the one `:ancestry-digest`
    // answers there. It
    // is no text to hold here: a page's record holds when its file
    // was last modified (`::modified`), and the fixture is written
    // anew for every run, so the digest of every node under the page
    // moves with it.
    let lines = results(qua(
        &d,
        &["--ancestry-digest", "//paragraph:provenance", "s=web:site"],
    ));
    let digests = qua(&d, &["//paragraph:ancestry-digest", "s=web:site"]);
    assert_eq!(lines.len(), digests.len());
    let mut lines: Vec<String> = lines
        .iter()
        .zip(&digests)
        .map(|(line, digest)| {
            assert_eq!(digest.len(), 64, "{digest}");
            line.strip_suffix(&format!("**{digest}"))
                .unwrap_or_else(|| panic!("{line}: the line bears {digest}"))
                .to_string()
        })
        .collect();
    lines.sort();
    assert_eq!(
        lines,
        [
            r#"?s:/sites/localhost/pages/"odyssey notes.html"!/section/paragraph#localhost/"odyssey notes.html""#,
            "?s:/sites/localhost/pages/iliad.html!/section/paragraph[1]#localhost/iliad.html",
            "?s:/sites/localhost/pages/iliad.html!/section/paragraph[2]#localhost/iliad.html",
        ]
    );
    let mut references = qua(&d, &["//paragraph | %(me = $$_)", "s=web:site"]);
    references.sort();
    assert_eq!(
        references,
        [
            r#"%(me = /s/sites/localhost/pages/"odyssey notes.html"!/section/paragraph)"#,
            "%(me = /s/sites/localhost/pages/iliad.html!/section/paragraph[1])",
            "%(me = /s/sites/localhost/pages/iliad.html!/section/paragraph[2])",
        ]
    );
    held(&d, &["web:site"], false);
    held(&d, &["s=web:site"], false);
    let _ = std::fs::remove_dir_all(&d);
}
