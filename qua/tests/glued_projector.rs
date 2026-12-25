//! A projector glued to a path is the first command of the pipeline
//! (the user's ruling of 2026-12-08, AS177: "using the pipe form as
//! the canonical in all cases except the union case that cannot cover
//! it"; spec: Projection by the Glued Colon). `/books/*:%(::lines)`
//! is `/books/* | %(::lines)`: the threads stand on the path's nodes
//! and take the projector's value as their topic, and the canonical
//! text writes the projector after the pipe, as it writes every chain
//! of a branch that stands alone. In a union each branch keeps its
//! own, read on its own threads, and the canonical text keeps it
//! glued.
//!
//! Until 0.78 the path was the operand of an expression on the root's
//! thread, a thread a node, each standing at the root: a read after
//! the glued shape read the root (the document's own title here), a
//! node kept after it was the root, and a union was refused.
//!
//! Every value held here is what the tool printed when the work was
//! built, read against the specification's sentences before it was
//! kept.

use std::path::{Path, PathBuf};

const DOC_JSON: &str = r#"{"title": "Odyssey", "books": [{"title": "Telemachus", "lines": 444}, {"title": "Pylos", "lines": 434}, {"title": "Sparta", "lines": 497}]}
"#;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-glued-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("doc.json"), DOC_JSON).unwrap();
    dir
}

/// Standard output without its last line end, standard error
/// trimmed, and whether the run succeeded.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("HOME", dir)
        .env_remove("QUARB_TRACK")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

/// One run held to what it printed, what it said and how it ended.
fn held(dir: &Path, args: &[&str], out: &str, err: &str, good: bool) {
    assert_eq!(
        qua(dir, args),
        (out.to_string(), err.to_string(), good),
        "{args:?}"
    );
}

/// After a structured projector, a list, a table shape, a key held
/// after two colons and a computed core key, each glued to the path: a
/// property read answers the node's (the root's title is `Odyssey`),
/// `$$_` is the node, a condition is asked of the node, and the field of
/// the record is read on the topic. Each pipe form beside it answers the
/// same.
#[test]
fn the_threads_stand_on_the_paths_nodes() {
    let d = fixture("the-threads-stand-on-the-paths-nodes");
    held(
        &d,
        &["/books/*:%(::lines) | ::title", "doc.json"],
        r#"Telemachus
Pylos
Sparta"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/* | %(::lines) | ::title", "doc.json"],
        r#"Telemachus
Pylos
Sparta"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/*:%(::lines) | $$_", "doc.json"],
        r#"/books/1
/books/2
/books/3"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/*:%(::lines) | [::lines > 440] | :lines", "doc.json"],
        r#"444
497"#,
        "",
        true,
    );
    held(
        &d,
        &[r#"/books/*::("lines") | ::title"#, "doc.json"],
        r#"Telemachus
Pylos
Sparta"#,
        "",
        true,
    );
    held(
        &d,
        &[r#"/books/* | ::("lines") | ::title"#, "doc.json"],
        r#"Telemachus
Pylos
Sparta"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/*:@(::title; ::lines) | ::title", "doc.json"],
        r#"Telemachus
Pylos
Sparta"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/*:#(::title; ::lines) | ::lines", "doc.json"],
        r#"444
434
497"#,
        "",
        true,
    );
    held(
        &d,
        &[r#"/books/*[1]:("na" ++ "me")"#, "doc.json"],
        "1",
        "",
        true,
    );
    held(
        &d,
        &["/books/*[1]:%(::title; ::lines)", "doc.json"],
        r#"%(title = "Telemachus"; lines = 444)"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/*[1]:@(::title; ::lines)", "doc.json"],
        r#"@("Telemachus"; 444)"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/*[1]:#(::title; ::lines)", "doc.json"],
        r#"#(@(title; lines);
  %("Telemachus"; 444))"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// After a simple projection the shape is read on the node still, and
/// the projection's value is the topic its fields would read.
#[test]
fn a_shape_after_a_projection() {
    let d = fixture("a-shape-after-a-projection");
    held(
        &d,
        &["/books/*::title:%(::lines)", "doc.json"],
        r#"%(lines = 444)
%(lines = 434)
%(lines = 497)"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/*::title | %(::lines)", "doc.json"],
        r#"%(lines = 444)
%(lines = 434)
%(lines = 497)"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/*::title:%(t = $_; ::lines)", "doc.json"],
        r#"%(t = "Telemachus"; lines = 444)
%(t = "Pylos"; lines = 434)
%(t = "Sparta"; lines = 497)"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A glued projector on any element of a union is read on that
/// element's threads: beside a simple projection, first or last, beside
/// another shape with no projection on either branch, and beside a plain
/// path. Where every branch writes the same one it is the pipeline's
/// first command. Each thread keeps its own position after the union.
#[test]
fn in_a_union_each_branch_keeps_its_own() {
    let d = fixture("in-a-union-each-branch-keeps-its-own");
    held(
        &d,
        &["/books/*[1]:%(::title) || /books/*[2]::title", "doc.json"],
        r#"%(title = "Telemachus")
Pylos"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/*[2]::title || /books/*[1]:%(::title)", "doc.json"],
        r#"Pylos
%(title = "Telemachus")"#,
        "",
        true,
    );
    held(
        &d,
        &[
            r#"/books/*[1]::("title") || /books/*[2]::lines"#,
            "doc.json",
        ],
        r#"Telemachus
434"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/*[1]:%(::title) || /books/*[2]:@(::lines)",
            "doc.json",
        ],
        r#"%(title = "Telemachus")
@(434)"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/*[1]:%(::title) || /books/*[2]:%(::title)",
            "doc.json",
        ],
        r#"%(title = "Telemachus")
%(title = "Pylos")"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/*[1]:%(::title) || /books/*[2]", "doc.json"],
        r#"%(title = "Telemachus")
/books/2"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/*[1]:%(::title) || /books/*[2]::title | ::lines",
            "doc.json",
        ],
        r#"444
434"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/*[1]:%(::title) || /books/*[2]:@(::lines) | $$_",
            "doc.json",
        ],
        r#"/books/1
/books/2"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A typed projector written bare in a record after the colon is the
/// typed read. Glued to a path the record is the record after the pipe,
/// item for item. The same holds on the explicit topic, in parentheses,
/// in a record nested in the record, before a read of the field and of
/// the node, and on a branch of a union. A cast that fails refuses as
/// after the pipe, and the canonical text is the pipe form.
///
/// 0.77.0 answered each of these. The record built on a thread that
/// stands on a node was then handed on with the projector in it,
/// `%(lines = ::lines<float>)`: on the explicit topic from dev 4ca789bd,
/// and glued to a path from dev e3fc8904 (lang's finding of 2026-12-08
/// on the manual's own example).
#[test]
fn a_typed_item_in_a_record_after_the_colon() {
    let d = fixture("a-typed-item-in-a-record-after-the-colon");
    held(
        &d,
        &["/books/*:%(::lines<float>)", "doc.json"],
        r#"%(lines = 444.0)
%(lines = 434.0)
%(lines = 497.0)"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/* | %(::lines<float>)", "doc.json"],
        r#"%(lines = 444.0)
%(lines = 434.0)
%(lines = 497.0)"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/* | $_:%(::lines<float>)", "doc.json"],
        r#"%(lines = 444.0)
%(lines = 434.0)
%(lines = 497.0)"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/* | ($_:%(::lines<float>))", "doc.json"],
        r#"%(lines = 444.0)
%(lines = 434.0)
%(lines = 497.0)"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/*[1]:%(t = %(::title<text>; ::lines<float>); ::lines<int>)",
            "doc.json",
        ],
        r#"%(t = %(title = "Telemachus"; lines = 444.0); lines = 444)"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/*[1] | %(t = %(::title<text>; ::lines<float>); ::lines<int>)",
            "doc.json",
        ],
        r#"%(t = %(title = "Telemachus"; lines = 444.0); lines = 444)"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/*[1] | $_:%(t = %(::title<text>; ::lines<float>); ::lines<int>)",
            "doc.json",
        ],
        r#"%(t = %(title = "Telemachus"; lines = 444.0); lines = 444)"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/*:%(::lines<float>) | :lines", "doc.json"],
        r#"444.0
434.0
497.0"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/*:%(::lines<float>) | ::title", "doc.json"],
        r#"Telemachus
Pylos
Sparta"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/*[1]:%(::lines<float>) || /books/*[2]::title",
            "doc.json",
        ],
        r#"%(lines = 444.0)
Pylos"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "/books/*[2]::title || /books/*[1]:%(::lines<float>)",
            "doc.json",
        ],
        r#"Pylos
%(lines = 444.0)"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/*[1]:@(::title<text>; ::lines<float>)", "doc.json"],
        r#"@("Telemachus"; 444.0)"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/*[1]:#(::title<text>; ::lines<float>)", "doc.json"],
        r#"#(@(title; lines);
  %("Telemachus"; 444.0))"#,
        "",
        true,
    );
    held(
        &d,
        &["/books/*[1]:%(::title<int>)", "doc.json"],
        "",
        r#"error REFUSED (query): refused: 'title' is declared int, and holds "Telemachus", which does not cast to it"#,
        false,
    );
    held(
        &d,
        &["/books/*[1] | %(::title<int>)", "doc.json"],
        "",
        r#"error REFUSED (query): refused: 'title' is declared int, and holds "Telemachus", which does not cast to it"#,
        false,
    );
    held(
        &d,
        &["--expand", "/books/*:%(::lines<float>)"],
        "/books/* | %(::lines<float>)",
        "",
        true,
    );
    held(
        &d,
        &[
            "--expand",
            "/books/*[1]:%(t = %(::title<text>; ::lines<float>); ::lines<int>)",
        ],
        "/books/*[1] | %(t = ($_ | %(::title<text>; ::lines<float>)); ::lines<int>)",
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Under `--prov` each field of a record glued to a path has the origin
/// its item read, a typed item as an untyped one and in a nested record
/// too: the lines the record after the pipe prints. The record on the
/// explicit topic prints them as well, a record or a list nested in it
/// too (a typed field there had no origin until 0.79). A list shape
/// applied on a node, glued to the path or on the topic, keeps a part
/// an item as the list after the pipe does, so an item read back
/// answers its own origin (the origins of all its items were one line).
/// A table shape keeps a part a cell, as the record keeps one a field
/// (the user's ruling AS158, built 2026-12-16: a column read on the
/// table then answers its own cell's origin; the row was one line).
#[test]
fn a_typed_item_keeps_what_it_was_read_from() {
    let d = fixture("a-typed-item-keeps-what-it-was-read-from");
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/*[1]:%(::title; ::lines<float>)",
            "doc.json",
        ],
        r#"%(title = "Telemachus"; lines = 444.0)
    title  doc:/books/1::title
    lines  doc:/books/1::lines"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/*[1] | %(::title; ::lines<float>)",
            "doc.json",
        ],
        r#"%(title = "Telemachus"; lines = 444.0)
    title  doc:/books/1::title
    lines  doc:/books/1::lines"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/*[1]:%(t = %(::title<text>; ::lines<float>); ::lines<int>)",
            "doc.json",
        ],
        r#"%(t = %(title = "Telemachus"; lines = 444.0); lines = 444)
    t:title  doc:/books/1::title
    t:lines  doc:/books/1::lines
    lines    doc:/books/1::lines"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/*[1] | %(t = %(::title<text>; ::lines<float>); ::lines<int>)",
            "doc.json",
        ],
        r#"%(t = %(title = "Telemachus"; lines = 444.0); lines = 444)
    t:title  doc:/books/1::title
    t:lines  doc:/books/1::lines
    lines    doc:/books/1::lines"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/*[1] | $_:%(::title; ::lines<float>)",
            "doc.json",
        ],
        r#"%(title = "Telemachus"; lines = 444.0)
    title  doc:/books/1::title
    lines  doc:/books/1::lines"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/*[1] | $_:%(::title; n = %(::lines<float>; ::title<text>); l = @(::lines<float>; ::title))",
            "doc.json",
        ],
        r#"%(title = "Telemachus"; n = %(lines = 444.0; title = "Telemachus"); l = @(444.0; "Telemachus"))
    title    doc:/books/1::title
    n:lines  doc:/books/1::lines
    n:title  doc:/books/1::title
    l[1]     doc:/books/1::lines
    l[2]     doc:/books/1::title"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/*[1]:@(::title; ::lines<float>)",
            "doc.json",
        ],
        r#"@("Telemachus"; 444.0)
    [1]  doc:/books/1::title
    [2]  doc:/books/1::lines"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/*[1] | $_:@(::title; ::lines)",
            "doc.json",
        ],
        r#"@("Telemachus"; 444)
    [1]  doc:/books/1::title
    [2]  doc:/books/1::lines"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/*[1] | @(::title; ::lines<float>)",
            "doc.json",
        ],
        r#"@("Telemachus"; 444.0)
    [1]  doc:/books/1::title
    [2]  doc:/books/1::lines"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/*[1]:@(::title; %(::lines<float>)) | $_[2]",
            "doc.json",
        ],
        r#"%(lines = 444.0)
    lines  doc:/books/1::lines"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--reproducible",
            "--prov",
            "/books/*[1]:#(::title; ::lines<float>)",
            "doc.json",
        ],
        r#"#(@(title; lines);
  %("Telemachus"; 444.0))
    [1]:title  doc:/books/1::title
    [1]:lines  doc:/books/1::lines"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A branch alone prints its projector after the pipe: the record bare,
/// a key held after two colons bare, and a list, a table shape and a
/// computed key on the topic. In a union the projector stays glued to
/// its branch. The path read as a command from the root, a thread at
/// the root as before, prints as that.
#[test]
fn the_canonical_text() {
    let d = fixture("the-canonical-text");
    held(
        &d,
        &["--expand", "/books/*:%(::title)"],
        "/books/* | %(::title)",
        "",
        true,
    );
    held(
        &d,
        &["--expand", "/books/*:%(::title) | :title"],
        "/books/* | %(::title) | :title",
        "",
        true,
    );
    held(
        &d,
        &["--expand", r#"/books/*::("title")"#],
        r#"/books/* | ::("title")"#,
        "",
        true,
    );
    held(
        &d,
        &["--expand", "/books/*:@(::title; ::lines)"],
        "/books/* | $_:@(::title; ::lines)",
        "",
        true,
    );
    held(
        &d,
        &["--expand", "/books/*:#(::title; ::lines)"],
        "/books/* | $_:#(::title; ::lines)",
        "",
        true,
    );
    held(
        &d,
        &["--expand", r#"/books/*:("na" ++ "me")"#],
        r#"/books/* | $_:("na" ++ "me")"#,
        "",
        true,
    );
    held(
        &d,
        &["--expand", "/books/*::title:%(::lines)"],
        "/books/*::title | %(::lines)",
        "",
        true,
    );
    held(
        &d,
        &["--expand", "/books/*[1]:%(::title) || /books/*[2]::title"],
        "/books/*[1]:%(::title) || /books/*[2]::title",
        "",
        true,
    );
    held(
        &d,
        &[
            "--expand",
            r#"/books/*[2]::title || /books/*[1]::("title")"#,
        ],
        r#"/books/*[2]::title || /books/*[1]::("title")"#,
        "",
        true,
    );
    held(
        &d,
        &[
            "--expand",
            "/books/*[1]:%(::title) || /books/*[2]:@(::lines)",
        ],
        "/books/*[1]:%(::title) || /books/*[2]:@(::lines)",
        "",
        true,
    );
    held(
        &d,
        &[
            "--expand",
            "/books/*[1]:%(::title) || /books/*[2]:%(::title)",
        ],
        "/books/*[1] || /books/*[2] | %(::title)",
        "",
        true,
    );
    held(
        &d,
        &["--expand", r#"^ | /books/*::("title")"#],
        r#"^ | (/books/*::("title"))"#,
        "",
        true,
    );
    held(
        &d,
        &[r#"^ | /books/*::("title") | $$_"#, "doc.json"],
        r#"/
/
/"#,
        "",
        true,
    );
    let _ = std::fs::remove_dir_all(&d);
}
