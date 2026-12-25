//! `| markdown` and `| html` write a document's table as a table
//! (the user's ruling of 2026-12-03, AS30 B). The text reading
//! lowers a table to a list of rows, a row to a list of cells that
//! carry their column as `::lemma`, and until 0.76.0 both writers
//! wrote that list: a numbered item per row holding a bullet per
//! cell. Markdown writes a pipe table now, HTML a `<table>`. Only
//! the writers changed: what a query reads of the table is as it
//! was.

use std::path::{Path, PathBuf};

const POEM: &str = "# The poem\n\nThree canticles.\n\n\
| Canticle | Cantos | Realm |\n\
|----------|-------:|-------|\n\
| Inferno | 34 | Hell |\n\
| Purgatorio | 33 | |\n\
| Paradiso | 33 | a\\|b |\n\n\
Last words.\n";

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-tablewriter-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("poem.md"), POEM).unwrap();
    std::fs::write(
        dir.join("works.html"),
        "<html><body><table><caption>Works</caption>\
         <tr><th>work</th><th>year</th></tr>\
         <tr><td>Faust</td><td>1808</td></tr>\
         <tr><td>Candide &amp; more</td><td></td></tr></table>\
         <table><tr><td>a</td><td>b</td></tr><tr><td>c</td><td>d</td></tr></table>\
         </body></html>\n",
    )
    .unwrap();
    dir
}

/// `qua` over a query and a target: standard output as printed.
fn ok(dir: &Path, query: &str, target: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args([query, target])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{query} {target}: {err}");
    assert_eq!(err, "", "{query} {target}");
    String::from_utf8_lossy(&out.stdout).trim_end().to_string()
}

/// A pipe table read from Markdown is written as one: the header
/// row, the delimiter row, a row per row. A cell left empty is
/// empty, and a `|` in a cell keeps its backslash.
#[test]
fn markdown_writes_a_pipe_table() {
    let d = fixture("md");
    assert_eq!(
        ok(&d, "^ | markdown", "text:poem.md"),
        "# The poem\n\nThree canticles.\n\n\
         | Canticle | Cantos | Realm |\n\
         |---|---|---|\n\
         | Inferno | 34 | Hell |\n\
         | Purgatorio | 33 |  |\n\
         | Paradiso | 33 | a\\|b |\n\n\
         Last words."
    );
    // the table alone, from its node
    assert_eq!(
        ok(&d, "//*<tabula> | markdown", "text:poem.md"),
        "| Canticle | Cantos | Realm |\n\
         |---|---|---|\n\
         | Inferno | 34 | Hell |\n\
         | Purgatorio | 33 |  |\n\
         | Paradiso | 33 | a\\|b |"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// What is written reads back as the same table: `| #` over the
/// source and over its own Markdown agree.
#[test]
fn the_written_table_reads_back() {
    let d = fixture("roundtrip");
    let written = ok(&d, "^ | markdown", "text:poem.md");
    std::fs::write(d.join("again.md"), format!("{written}\n")).unwrap();
    let read = ok(&d, "//*<tabula> | #", "text:poem.md");
    assert_eq!(
        read,
        "#(@(Canticle; Cantos; Realm);\n  %(\"Inferno\"; 34; \"Hell\");\n  \
         %(\"Purgatorio\"; 33; null);\n  %(\"Paradiso\"; 33; \"a|b\"))"
    );
    assert_eq!(ok(&d, "//*<tabula> | #", "text:again.md"), read);
    assert_eq!(
        ok(&d, "^ | ::", "text:again.md"),
        ok(&d, "^ | ::", "text:poem.md")
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// HTML: the caption inside the table, a `<thead>` where there are
/// headers, the rows in `<tbody>`, the text escaped. In Markdown the
/// caption is the paragraph before the table. A table without
/// headers is written by position.
#[test]
fn html_writes_a_table_element() {
    let d = fixture("html");
    assert_eq!(
        ok(&d, "//*<tabula>[1] | html", "text:works.html"),
        "<table>\n<caption>Works</caption>\n<thead>\n\
         <tr><th>work</th><th>year</th></tr>\n</thead>\n<tbody>\n\
         <tr><td>Faust</td><td>1808</td></tr>\n\
         <tr><td>Candide &amp; more</td><td></td></tr>\n</tbody>\n</table>"
    );
    assert_eq!(
        ok(&d, "//*<tabula>[1] | markdown", "text:works.html"),
        "Works\n\n| work | year |\n|---|---|\n| Faust | 1808 |\n| Candide & more |  |"
    );
    assert_eq!(
        ok(&d, "//*<tabula>[2] | html", "text:works.html"),
        "<table>\n<tbody>\n<tr><td>a</td><td>b</td></tr>\n\
         <tr><td>c</td><td>d</td></tr>\n</tbody>\n</table>"
    );
    assert_eq!(
        ok(&d, "//*<tabula>[2] | markdown", "text:works.html"),
        "|  |  |\n|---|---|\n| a | b |\n| c | d |"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// What a query reads is as it was: the rows and the cells are the
/// reading's nodes, and a cell's text is its column and its value.
#[test]
fn the_reading_is_as_it_was() {
    let d = fixture("reading");
    assert_eq!(ok(&d, "//*<tabula>/*<row> @| count", "text:poem.md"), "3");
    assert_eq!(
        ok(&d, "//*<tabula>/*[1]//*<cell>::", "text:poem.md"),
        "Canticle: Inferno\nCantos: 34\nRealm: Hell"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// On a mount without a reading a table is a node of the format's
/// own tree, a web page's `table` element or the Markdown adapter's
/// table. It carries `tabula` and `| #` reads it, and the writers
/// write "the table that `| #` reads of the node, its header, its
/// spans repeated and its rows" (spec, The node serializers). They
/// wrote a paragraph of its prose, the cells run together
/// (`workyear`, then `Faust1808`): lang's finding of 2026-12-21.
/// Each cell is its text as written, as the text reading's table is
/// written, so the two mounts of a file write one table.
#[test]
fn a_table_of_a_plain_mount_is_written_as_a_table() {
    let dir = fixture("plain");
    std::fs::write(
        dir.join("cells.html"),
        "<html><body><table><tr><th>work</th><th>n</th></tr>\
         <tr><td>Faust</td><td>1,234</td></tr>\
         <tr><td>Emma</td><td>n/a</td></tr>\
         <tr><td colspan=\"2\">both</td></tr></table></body></html>\n",
    )
    .unwrap();
    assert_eq!(
        ok(&dir, "//*<tabula> | markdown", "works.html"),
        "Works\n\n\
         | work | year |\n|---|---|\n| Faust | 1808 |\n| Candide & more |  |\n\
         |  |  |\n|---|---|\n| a | b |\n| c | d |"
    );
    assert_eq!(
        ok(&dir, "//*<tabula>[1] | html", "works.html"),
        "<table>\n<caption>Works</caption>\n<thead>\n\
         <tr><th>work</th><th>year</th></tr>\n</thead>\n<tbody>\n\
         <tr><td>Faust</td><td>1808</td></tr>\n\
         <tr><td>Candide &amp; more</td><td></td></tr>\n</tbody>\n</table>"
    );
    assert_eq!(
        ok(&dir, "//*<tabula> | markdown", "poem.md"),
        "| Canticle | Cantos | Realm |\n|---|---|---|\n\
         | Inferno | 34 | Hell |\n| Purgatorio | 33 |  |\n| Paradiso | 33 | a\\|b |"
    );
    // a cell as written, where the table value has a null for the
    // null word, and a spanning cell in each column it covers
    assert_eq!(
        ok(&dir, "//*<tabula> | markdown", "cells.html"),
        "| work | n |\n|---|---|\n| Faust | 1,234 |\n| Emma | n/a |\n| both | both |"
    );
    // the two mounts of a file write one table
    for file in ["works.html", "poem.md", "cells.html"] {
        for writer in ["markdown", "html"] {
            let query = format!("//*<tabula> | {writer}");
            assert_eq!(
                ok(&dir, &query, file),
                ok(&dir, &query, &format!("text:{file}")),
                "{file} {writer}"
            );
        }
    }
}
