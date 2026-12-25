//! "Any block element's id names its block" (Readings, the web
//! reading), for the parts fix F48 left: a table's row and cell are
//! items of the reading and bear their own; a caption, a header and
//! a term are lemmas, no nodes of their own, and name the block they
//! are the lemma of; a definition names its item; an image, which the
//! reading makes no node of, is a point where it stands. Each was an
//! id that named nothing, and a link to it an undefined reference
//! (lang's reading of 2026-12-19). A figure's id names the block the
//! figure holds, its listing or its table, as it names its quotation,
//! and is a point over an image alone.

use std::path::{Path, PathBuf};

const PAGE: &str = r##"<html><body>
<h1 id="top">Works and Days</h1>
<p id="p1">Before the list.</p>
<dl id="gloss">
<dt id="t-eris">Eris</dt><dd id="d-eris">Strife, of two kinds.</dd>
<dt>Dike</dt><dd id="d-dike"><p>Justice.</p><p>Daughter of Zeus.</p></dd>
<dt id="t-horkos">Horkos</dt><dt><a id="t-oath">Oath</a></dt><dd>Runs beside crooked judgments.</dd>
</dl>
<table id="tab">
<caption id="cap">The ages</caption>
<thead id="head"><tr id="r-head"><th id="h-age">Age</th><th>Metal</th></tr></thead>
<tbody>
<tr id="r-gold"><td id="c-gold">First</td><td>gold</td></tr>
<tr><td>Second</td><td id="c-silver">silver <span id="in-silver">and</span> lesser</td></tr>
<tr id="r-empty"><td></td><td id="c-none"></td></tr>
</tbody>
</table>
<p>Then a plough <img id="pic-in" src="a.png" alt="plough"> in the line.</p>
<img id="pic-block" src="b.png" alt="oxen">
<figure id="f-pre"><pre>Works and Days</pre><figcaption>The title</figcaption></figure>
<figure id="f-tab"><table><tr><td>plough</td><td>oxen</td></tr></table></figure>
<figure id="f-img"><img src="c.png" alt="a cart"><figcaption>A cart</figcaption></figure>
<p>After. See <a href="#t-eris">Eris</a>, <a href="#d-eris">strife</a>, <a href="#d-dike">justice</a>,
<a href="#t-oath">oath</a>, <a href="#cap">ages</a>, <a href="#h-age">age</a>, <a href="#r-gold">gold</a>,
<a href="#c-silver">silver</a>, <a href="#in-silver">and</a>, <a href="#c-none">none</a>,
<a href="#pic-in">the plough</a>, <a href="#pic-block">the oxen</a>, <a href="#f-pre">the title</a>,
<a href="#f-tab">the pair</a>, <a href="#f-img">the cart</a> and <a href="#nowhere">nowhere</a>.</p>
</body></html>
"##;

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-part-ids-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("works.html"), PAGE).unwrap();
    dir
}

/// Standard output and standard error, each without its last line
/// end.
fn qua(dir: &Path, query: &str) -> (String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .args([query, "text:works.html"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim_end().to_string(),
        String::from_utf8_lossy(&out.stderr).trim_end().to_string(),
    )
}

#[test]
fn a_link_to_a_part_by_its_id_lands() {
    let d = fixture("lands");
    // the one link that names nothing is the one undefined reference
    assert_eq!(
        qua(&d, "//*<undef-ref> | ::target"),
        ("#nowhere".to_string(), String::new())
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// What bears each name: the item for a term's id and for a
/// definition's where the item has none yet, the row and the cell for
/// theirs, and a point in the part where it bears a name already or
/// is no node (a second term's id, the caption's and the header's in
/// a table that has its own, an empty cell's in its row).
#[test]
fn each_id_names_its_part() {
    let d = fixture("names");
    assert_eq!(
        qua(&d, "//*<target> | %(:name; ::onym; :path)"),
        (WANT_NAMES.to_string(), String::new())
    );
    let _ = std::fs::remove_dir_all(&d);
}

const WANT_NAMES: &str = "%(name = \"section\"; onym = \"top\"; path = \"/section\")\n\
    %(name = \"paragraph\"; onym = \"p1\"; path = \"/section/paragraph[1]\")\n\
    %(name = \"unordered-list\"; onym = \"gloss\"; path = \"/section/unordered-list\")\n\
    %(name = \"unordered-item\"; onym = \"t-eris\"; path = \"/section/unordered-list/unordered-item[1]\")\n\
    %(name = \"anchor\"; onym = \"d-eris\"; path = \"/section/unordered-list/unordered-item[1]/anchor\")\n\
    %(name = \"unordered-item\"; onym = \"d-dike\"; path = \"/section/unordered-list/unordered-item[2]\")\n\
    %(name = \"unordered-item\"; onym = \"t-horkos\"; path = \"/section/unordered-list/unordered-item[3]\")\n\
    %(name = \"anchor\"; onym = \"t-oath\"; path = \"/section/unordered-list/unordered-item[3]/anchor\")\n\
    %(name = \"ordered-list\"; onym = \"tab\"; path = \"/section/ordered-list[1]\")\n\
    %(name = \"ordered-item\"; onym = \"r-gold\"; path = \"/section/ordered-list[1]/ordered-item[1]\")\n\
    %(name = \"unordered-item\"; onym = \"c-gold\"; path = \"/section/ordered-list[1]/ordered-item[1]/unordered-list/unordered-item[1]\")\n\
    %(name = \"unordered-item\"; onym = \"c-silver\"; path = \"/section/ordered-list[1]/ordered-item[2]/unordered-list/unordered-item[2]\")\n\
    %(name = \"anchor\"; onym = \"in-silver\"; path = \"/section/ordered-list[1]/ordered-item[2]/unordered-list/unordered-item[2]/anchor\")\n\
    %(name = \"ordered-item\"; onym = \"r-empty\"; path = \"/section/ordered-list[1]/ordered-item[3]\")\n\
    %(name = \"anchor\"; onym = \"c-none\"; path = \"/section/ordered-list[1]/ordered-item[3]/anchor\")\n\
    %(name = \"anchor\"; onym = \"cap\"; path = \"/section/ordered-list[1]/anchor[1]\")\n\
    %(name = \"anchor\"; onym = \"head\"; path = \"/section/ordered-list[1]/anchor[2]\")\n\
    %(name = \"anchor\"; onym = \"r-head\"; path = \"/section/ordered-list[1]/anchor[3]\")\n\
    %(name = \"anchor\"; onym = \"h-age\"; path = \"/section/ordered-list[1]/anchor[4]\")\n\
    %(name = \"anchor\"; onym = \"pic-in\"; path = \"/section/paragraph[2]/anchor[1]\")\n\
    %(name = \"anchor\"; onym = \"pic-block\"; path = \"/section/paragraph[2]/anchor[2]\")\n\
    %(name = \"verbatim\"; onym = \"f-pre\"; path = \"/section/verbatim\")\n\
    %(name = \"anchor\"; onym = \"f-img\"; path = \"/section/paragraph[3]/anchor\")\n\
    %(name = \"ordered-list\"; onym = \"f-tab\"; path = \"/section/ordered-list[2]\")";

/// A table's rows and cells read as before beside the names: a point
/// in a row or a cell is no cell of it.
#[test]
fn the_named_table_reads_as_it_did() {
    let d = fixture("table");
    assert_eq!(
        qua(&d, "//*[::onym = \"tab\"] | #"),
        (WANT_TABLE.to_string(), String::new())
    );
    let _ = std::fs::remove_dir_all(&d);
}

// (two spaces open each row: written in one line, since a line
// continued with a backslash drops the white space that opens the
// next)
const WANT_TABLE: &str = "#(@(Age; Metal);\n  %(\"First\"; \"gold\");\n  %(\"Second\"; \"silver and lesser\");\n  %(null; null))";
