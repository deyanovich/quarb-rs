//! The provenance layer in a session (spec: The Provenance Layer,
//! Session settings; the user's rulings of 2026-12-05, D27 to D29):
//! `session(--prov)`, a cell of its own, asks for the layer with
//! every result that follows, and the session prints under each
//! result a line for each of its fields with where the field was
//! read, as the reference tool does under `--prov`. `--prov=off`
//! stops asking.
//!
//! A session's mounts answer a file's modification time as its
//! nodes' instant, the ladder's second rung, as the tool's do: until
//! 0.78 a session mounted its files with no target, and every
//! instant it answered was the moment of reading.
use std::io::Write;
use std::process::{Command, Stdio};

/// The fixture's files, each last modified at one fixed moment
/// (2001-09-09T01:46:40Z), so that the lines of the layer are the
/// same in every run.
fn dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("quai-layer-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    for (name, text) in [
        (
            "lib.csv",
            "title,genre,pages\nThe Iliad,epic,560\nThe Odyssey,epic,430\n",
        ),
        ("notes.json", r#"{"rooms": [{"n": 1}, {"n": 2}]}"#),
    ] {
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(at)
            .unwrap();
    }
    dir
}

/// The ancestry digest of the first and of the second row of
/// `lib.csv`, which an entry of the provenance layer bears after `**`
/// where the session asks for it (spec: Digests), as the session
/// printed them.
const OF_ROW: [&str; 2] = [
    "cfe46be356ac5c0cae7130396522cc2e9aff00e044ba97a67e53b507636ed6f5",
    "08c53d35ccf07eaee6c15ea542b08f964edd082d8c23cb9c31c27b7e5fd233f7",
];

fn quai(dir: &std::path::Path, args: &[&str], lines: &str) -> (String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_quai"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("QUARB_LOCALE", "C")
        .env_remove("QUARB_TRACK")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(lines.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// A notebook: the cell that sets the setting prints nothing, and
/// every cell after it has its results with the layer's lines under
/// them. The statement is a setting of the session wherever it
/// stands: at the head of a query it holds for that query and for
/// the cells after it, as a cell of its own does.
#[test]
fn a_notebook_shows_the_layer_where_the_session_asks() {
    let d = dir("nb");
    std::fs::write(
        d.join("nb.quai"),
        "    mount lib=lib.csv;\n\n\
         \x20   /lib/row[1] | %(t = ::title; n = 1)\n\n\
         \x20   session(--prov)\n\n\
         \x20   /lib/row[1] | %(t = ::title; n = 1)\n\n\
         \x20   /lib/row::title\n\n\
         \x20   session(--prov=off) | /lib/row[1]::title\n\n\
         \x20   /lib/row[1]::title\n\n\
         \x20   session(--prov) | /lib/row[2]::title\n\n\
         \x20   /lib/row[2]::pages\n",
    )
    .unwrap();
    let (out, err) = quai(&d, &["--run", "nb.quai"], "");
    let at = "@2001-09-09T01:46:40Z";
    let want = format!(
        "&1  mount lib=lib.csv;\n\n\
         &2  /lib/row[1] | %(t = ::title; n = 1)\n\
         \x20   %(t = \"The Iliad\"; n = 1)\n\n\
         &3  session(--prov)\n\n\
         &4  /lib/row[1] | %(t = ::title; n = 1)\n\
         \x20   %(t = \"The Iliad\"; n = 1)\n\
         \x20       t  lib:/row[1]::title{at}\n\
         \x20       n\n\n\
         &5  /lib/row::title\n\
         \x20   The Iliad\n\
         \x20       lib:/row[1]::title{at}\n\
         \x20   The Odyssey\n\
         \x20       lib:/row[2]::title{at}\n\n\
         &6  session(--prov=off) | /lib/row[1]::title\n\
         \x20   The Iliad\n\n\
         &7  /lib/row[1]::title\n\
         \x20   The Iliad\n\n\
         &8  session(--prov) | /lib/row[2]::title\n\
         \x20   The Odyssey\n\
         \x20       lib:/row[2]::title{at}\n\n\
         &9  /lib/row[2]::pages\n\
         \x20   430\n\
         \x20       lib:/row[2]::pages{at}\n"
    );
    assert!(out.starts_with(&want), "{out}\n{err}");
    let _ = std::fs::remove_dir_all(&d);
}

/// The lines of a session typed at the prompt, over one file at the
/// apex: the same lines under each result.
#[test]
fn a_typed_session_shows_the_layer() {
    let d = dir("typed");
    let (out, err) = quai(
        &d,
        &["lib.csv"],
        "session(--prov)\n/row[2] | %(t = ::title; p = ::pages)\nsession\n",
    );
    let at = "@2001-09-09T01:46:40Z";
    assert!(
        out.contains(&format!(
            "%(t = \"The Odyssey\"; p = \"430\")\n\
             \x20   t  lib:/row[2]::title{at}\n\
             \x20   p  lib:/row[2]::pages{at}\n"
        )),
        "{out}\n{err}"
    );
    assert!(
        out.contains(
            "%(pretty = \"off\"; precision = 6; diagnostics = \"warning\"; prov = true)\n"
        ),
        "{out}\n{err}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A file's modification time is the instant of its nodes in a
/// session, under a name and at the apex, as in the reference tool.
#[test]
fn a_session_answers_a_files_modification_time() {
    let d = dir("instant");
    let record = "%(i = 2001-09-09T01:46:40Z; f = \"source\")";
    for (args, query) in [
        (
            vec!["lib=lib.csv"],
            "/lib/row[1]:%provenance | %(i = :instant; f = :instant-from)",
        ),
        (
            vec!["lib.csv"],
            "/row[1]:%provenance | %(i = :instant; f = :instant-from)",
        ),
        (
            vec!["lib=lib.csv", "notes=notes.json"],
            "/notes/rooms/1:%provenance | %(i = :instant; f = :instant-from)",
        ),
    ] {
        let (out, err) = quai(&d, &args, &format!("{query}\n"));
        assert!(out.contains(record), "{args:?}: {out}\n{err}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// `session(--reproducible)` holds back the instants that vary with
/// the machine and the run (the user's ruling of 2026-12-07, AS118):
/// the lines of the layer in a notebook are then the same wherever
/// it is run, and `--reproducible=off` brings the file's time back.
#[test]
fn a_reproducible_session_prints_no_instant_of_the_machine() {
    let d = dir("reproducible");
    std::fs::write(
        d.join("nb.quai"),
        "    mount lib=lib.csv;\n\n\
         \x20   session(--reproducible --prov --ancestry-digest)\n\n\
         \x20   /lib/row[1] | %(t = ::title; n = 1)\n\n\
         \x20   /lib/row[2]:provenance\n\n\
         \x20   session(--reproducible=off)\n\n\
         \x20   /lib/row[2]::title\n\n\
         \x20   session(--prov=off)\n\n\
         \x20   /lib/row[1]::title\n\n\
         \x20   session\n\n\
         \x20   session(--ancestry-digest=off)\n\n\
         \x20   /lib/row[1]::title\n",
    )
    .unwrap();
    let (out, err) = quai(&d, &["--run", "nb.quai"], "");
    // (a digest that the session asks for is the data's own and
    // stays: a line of the provenance layer ends in it, and so does
    // the provenance string a query reads. With the place no longer
    // asked the session shows the digests alone, each entry its
    // instant and its digest, and with no digest asked nothing.)
    let [one, two] = OF_ROW;
    let want = format!(
        "&1  mount lib=lib.csv;\n\n\
         &2  session(--reproducible --prov --ancestry-digest)\n\n\
         &3  /lib/row[1] | %(t = ::title; n = 1)\n\
         \x20   %(t = \"The Iliad\"; n = 1)\n\
         \x20       t  lib:/row[1]::title**{one}\n\
         \x20       n\n\n\
         &4  /lib/row[2]:provenance\n\
         \x20   ?lib:/row[2]**{two}\n\
         \x20       lib:/row[2]**{two}\n\n\
         &5  session(--reproducible=off)\n\n\
         &6  /lib/row[2]::title\n\
         \x20   The Odyssey\n\
         \x20       lib:/row[2]::title@2001-09-09T01:46:40Z**{two}\n\n\
         &7  session(--prov=off)\n\n\
         &8  /lib/row[1]::title\n\
         \x20   The Iliad\n\
         \x20       @2001-09-09T01:46:40Z**{one}\n\n\
         &9  session\n\
         \x20   %(pretty = \"off\"; precision = 6; diagnostics = \"warning\"; \
         ancestry-digest = true)\n\n\
         &10  session(--ancestry-digest=off)\n\n\
         &11  /lib/row[1]::title\n\
         \x20   The Iliad\n"
    );
    assert!(out.starts_with(&want), "{out}\n{err}");
    let _ = std::fs::remove_dir_all(&d);
}
