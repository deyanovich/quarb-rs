//! Where a mark of a text stands, by one rule for every producer and
//! every kind of mark (the Readings, The Apparatus: "a document's
//! apparatus survives the text-model reading intact"; "In every case
//! the edge leaves the node the callout stands in, or a token of it,
//! and never a neighbouring block").
//!
//! The review of 2026-12-17 found the rule written out arm by arm and
//! producer by producer, each copy with a case the others had not
//! (text B4 to B11, mended by R1 and R2): the lowering read where a
//! mark stands in three arms of one function, the HTML reader kept a
//! run's marks on a path of its own, the LaTeX reader copied its note
//! counters out and in by hand, and the koine route let go of the
//! marks of a line that holds nothing else.

use std::path::{Path, PathBuf};

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("qua-text-marks-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn tei(dir: &Path, name: &str, body: &str) {
    std::fs::write(
        dir.join(name),
        format!(
            "<TEI xmlns=\"http://www.tei-c.org/ns/1.0\">\n<text><body>\n{body}\n</body></text></TEI>\n"
        ),
    )
    .unwrap();
}

fn html(dir: &Path, name: &str, body: &str) {
    std::fs::write(
        dir.join(name),
        format!("<html><body>\n{body}\n</body></html>\n"),
    )
    .unwrap();
}

fn latex(dir: &Path, name: &str, body: &str) {
    std::fs::write(
        dir.join(name),
        format!("\\documentclass{{article}}\n\\begin{{document}}\n{body}\n\\end{{document}}\n"),
    )
    .unwrap();
}

fn answer(dir: &Path, query: &str, target: &str) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args([query, target])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{query} over {target}: {err}");
    assert_eq!(err.trim_end(), "", "{query} over {target}");
    String::from_utf8_lossy(&out.stdout).trim_end().to_string()
}

/// Every place of the text that cites a note: the node, its path and
/// the callout's place.
const CITES: &str =
    "*//*<noteref> | %(:name; p = :path; to = (-><note>::); at = (-><note> | $-::at))";

/// HTML: a run of bare text (an item's, a `div`'s, a quotation's)
/// keeps what a paragraph keeps. A callout set in `<sup>` or inside
/// `<em>` there was dropped, and its note with it (text B5).
#[test]
fn a_callout_inside_inline_markup_of_a_bare_run_is_read() {
    let d = scratch("bare-run");
    html(
        &d,
        "h.html",
        r##"<p>Arma<br>virumque cano.<sup><a role="doc-noteref" href="#f1">1</a></sup></p>
<ul><li>Troiae<br>qui primus<sup><a role="doc-noteref" href="#f2">2</a></sup> ab oris</li></ul>
<div>Italiam fato<sup><a role="doc-noteref" href="#f3">3</a></sup> profugus</div>
<blockquote>Laviniaque venit <em>litora<a role="doc-noteref" href="#f4">4</a></em></blockquote>
<aside role="doc-footnote" id="f1"><p>Note one.</p></aside>
<aside role="doc-footnote" id="f2"><p>Note two.</p></aside>
<aside role="doc-footnote" id="f3"><p>Note three.</p></aside>
<aside role="doc-footnote" id="f4"><p>Note four.</p></aside>"##,
    );
    assert_eq!(
        answer(&d, CITES, "text:h.html"),
        // (`Arma<br>virumque cano.` is nineteen characters: the line
        // break is a space in a paragraph too since 0.80, where the
        // two words read as one and the callout stood at 18)
        "%(name = \"paragraph\"; p = \"/paragraph[1]\"; to = \"Note one.\"; at = 19)\n\
         %(name = \"unordered-item\"; p = \"/unordered-list/unordered-item\"; to = \"Note two.\"; at = 17)\n\
         %(name = \"paragraph\"; p = \"/paragraph[2]\"; to = \"Note three.\"; at = 12)\n\
         %(name = \"blockquote\"; p = \"/blockquote\"; to = \"Note four.\"; at = 23)"
    );
    // an id inside such a run is a point, as it is in a paragraph
    html(
        &d,
        "i.html",
        r##"<ul><li>Troiae <span id="oris">qui primus</span> ab oris</li></ul>
<p>See <a href="#oris">the shores</a>.</p>"##,
    );
    assert_eq!(
        answer(&d, "//anchor | %(::onym; p = :path)", "text:i.html"),
        "%(onym = \"oris\"; p = \"/unordered-list/unordered-item/anchor\")"
    );
    assert_eq!(
        answer(&d, "//*<ref><undef-ref> @| count", "text:i.html"),
        "0"
    );
}

/// HTML: what a note's body holds is read in the order it is written
/// (text B6: a body of two paragraphs, or of text around an element,
/// came out last first).
#[test]
fn a_notes_body_is_read_in_document_order() {
    let d = scratch("body-order");
    html(
        &d,
        "h.html",
        r##"<p>Arma virumque cano.<a role="doc-noteref" href="#f1">1</a><a role="doc-noteref" href="#f2">2</a></p>
<aside role="doc-footnote" id="f1"><p>First paragraph of the note.</p><p>Second paragraph of the note.</p></aside>
<aside role="doc-footnote" id="f2">Text <a href="http://example.org/">link</a> tail.</aside>"##,
    );
    assert_eq!(
        answer(&d, r"^\footnote[1]/* | ::", "text:h.html"),
        "First paragraph of the note.\nSecond paragraph of the note."
    );
    assert_eq!(
        answer(&d, r"^\footnote[2] | ::", "text:h.html"),
        "Text link tail."
    );
}

/// A callout alone in a data cell: the cell holds no text and is no
/// node, and the edge leaves the row it stands in, with no place (the
/// Readings: "its edge leaves the row the cell stands in and carries
/// no `at`"; lang's BH1, awaiting the user's confirmation). It left
/// the paragraph before the table, at 0 (text B9). A header cell's
/// leaves the table, as it did.
#[test]
fn a_callout_alone_in_a_cell_leaves_its_row() {
    let d = scratch("cell");
    html(
        &d,
        "h.html",
        r##"<p>The paragraph before the table.</p>
<table><tr><th>Poet</th><th>Work<a role="doc-noteref" href="#f0">0</a></th></tr>
<tr><td>Homer</td><td><a role="doc-noteref" href="#f1">1</a></td></tr>
<tr><td><a role="doc-noteref" href="#f2">2</a></td><td>Commedia</td></tr>
<tr><td>Virgil</td><td>Aeneid<a role="doc-noteref" href="#f3">3</a></td></tr></table>
<p>After.</p>
<aside role="doc-footnote" id="f0"><p>Header note.</p></aside>
<aside role="doc-footnote" id="f1"><p>Lost work.</p></aside>
<aside role="doc-footnote" id="f2"><p>Poet unnamed.</p></aside>
<aside role="doc-footnote" id="f3"><p>Unfinished.</p></aside>"##,
    );
    assert_eq!(
        answer(&d, CITES, "text:h.html"),
        "%(name = \"ordered-list\"; p = \"/ordered-list\"; to = \"Header note.\"; at = null)\n\
         %(name = \"ordered-item\"; p = \"/ordered-list/ordered-item[1]\"; to = \"Lost work.\"; at = null)\n\
         %(name = \"ordered-item\"; p = \"/ordered-list/ordered-item[2]\"; to = \"Poet unnamed.\"; at = null)\n\
         %(name = \"unordered-item\"; p = \"/ordered-list/ordered-item[3]/unordered-list/unordered-item[2]\"; to = \"Unfinished.\"; at = 12)"
    );
}

/// A span met in a heading is cut from the heading's text (text B10:
/// its ends and its tokens were right, and `::` answered the empty
/// text).
#[test]
fn a_span_in_a_heading_answers_its_text() {
    let d = scratch("heading-span");
    tei(
        &d,
        "s.xml",
        "<div><head>The <hi rend=\"italic\">Iliad</hi> of <persName ref=\"#homer\">Homer</persName></head>\n\
         <p>Sing, goddess, the wrath of Achilles.</p></div>",
    );
    assert_eq!(
        answer(
            &d,
            r"^\*<span> | %(:name; t = ::; :::start; :::end; tk = (->token::))",
            "lit:s.xml"
        ),
        "%(name = \"emphasis\"; t = \"Iliad\"; start = 4; end = 9; tk = \"Iliad\")\n\
         %(name = \"annotation\"; t = \"Homer\"; start = 13; end = 18; tk = \"Homer\")"
    );
}

/// LaTeX: what another command's braces hold is read in place, its
/// marks with its prose (text B4: a `\cite` in `\emph{…}` was no
/// citation, a `\footnote` there no note).
#[test]
fn latex_marks_inside_another_commands_braces_are_read() {
    let d = scratch("braces");
    latex(
        &d,
        "x.tex",
        r"\section{Sources}\label{sec:sources}
Homer sang \emph{of the wrath \cite[I.1]{homer} of Achilles\footnote{A note inside emphasis.}},
and see \textbf{Section \ref{sec:sources}} with \index{wrath}\textit{an index\index{Achilles} mark}.
Outside: \cite{dante}.\footnote{A note outside.}
\begin{thebibliography}{9}
\bibitem{homer} Homer. \emph{Iliad}. Oxford, 1920.
\bibitem{dante} Dante Alighieri. \emph{La divina commedia}. Firenze, 1921.
\end{thebibliography}",
    );
    assert_eq!(
        answer(&d, "//cit | %(::target; ::locator)", "text:x.tex"),
        "%(target = \"homer\"; locator = \"I.1\")\n%(target = \"dante\"; locator = null)"
    );
    assert_eq!(answer(&d, "//bib[!<-cit]::onym", "text:x.tex"), "");
    assert_eq!(
        answer(&d, r"^\footnote | %(::onym; t = ::)", "text:x.tex"),
        "%(onym = \"1\"; t = \"A note inside emphasis.\")\n%(onym = \"2\"; t = \"A note outside.\")"
    );
    assert_eq!(
        answer(&d, "//ref | %(::target; t = ::)", "text:x.tex"),
        "%(target = \"sec:sources\"; t = \"Sources\")"
    );
    assert_eq!(
        answer(&d, "//index-mark::term", "text:x.tex"),
        "wrath\nAchilles"
    );
    // each callout at its place in the paragraph, whose prose is as
    // it was
    assert_eq!(
        answer(
            &d,
            "//*<noteref> | %(t = ::; at = (->footnote | $-::at))",
            "text:x.tex"
        ),
        "%(t = \"Homer sang of the wrath homer of Achilles, and see Section sec:sources with an \
         index mark. Outside: dante.\"; at = @(41; 106))"
    );
}

/// LaTeX: a note in a line of verse is numbered with the document's
/// (text B7: each line counted from one, so two lines cited the first
/// note of the text and their own notes were in no reading).
#[test]
fn latex_notes_in_verse_are_numbered_with_the_documents() {
    let d = scratch("verse-numbers");
    latex(
        &d,
        "v.tex",
        "Arma virumque cano.\\footnote{Prose note.}\n\n\\begin{verse}\n\
         Μῆνιν ἄειδε θεά\\footnote{On the goddess.} Πηληϊάδεω Ἀχιλῆος \\\\\n\
         οὐλομένην, ἣ μυρί᾽ Ἀχαιοῖς\\footnote{On the Achaeans.} ἄλγε᾽ ἔθηκε,\n\n\
         πολλὰς δ᾽ ἰφθίμους ψυχὰς Ἄϊδι προΐαψεν\n\\end{verse}\n\n\
         After the poem.\\footnote{Last note.}",
    );
    assert_eq!(
        answer(
            &d,
            r"^\footnote | %(::onym; t = ::; n = (<-footnote @| count))",
            "text:v.tex"
        ),
        "%(onym = \"1\"; t = \"Prose note.\"; n = 1)\n\
         %(onym = \"2\"; t = \"On the goddess.\"; n = 1)\n\
         %(onym = \"3\"; t = \"On the Achaeans.\"; n = 1)\n\
         %(onym = \"4\"; t = \"Last note.\"; n = 1)"
    );
    assert_eq!(
        answer(
            &d,
            "//*<noteref> | %(:name; ::taxis; to = (->footnote::); at = (->footnote | $-::at))",
            "text:v.tex"
        ),
        "%(name = \"paragraph\"; taxis = null; to = \"Prose note.\"; at = 19)\n\
         %(name = \"line\"; taxis = 1; to = \"On the goddess.\"; at = 15)\n\
         %(name = \"line\"; taxis = 2; to = \"On the Achaeans.\"; at = 26)\n\
         %(name = \"paragraph\"; taxis = null; to = \"Last note.\"; at = 15)"
    );
}

/// A line of verse that holds a mark and nothing else is no line, and
/// the mark is kept (text B8: the koine route let it go, the note
/// with its callout). A callout closes the line before it, and
/// leaves the block where no line precedes it (the Readings: "it
/// closes the line before it, through a stanza's end as well, and
/// where no line precedes it the edge leaves the block itself and
/// carries no `at`"; lang's BH2, awaiting the user's confirmation).
/// A milestone stands at the start of the line that follows.
#[test]
fn a_mark_alone_in_a_line_of_verse_is_kept() {
    let d = scratch("line-alone");
    tei(
        &d,
        "l1.xml",
        "<div><head>Ἰλιάς</head>\n<p>Prose before.</p><lg><l>Μῆνιν ἄειδε θεά</l>\
         <l><note>A note alone in a line.</note></l><l>οὐλομένην</l></lg><p>Prose after.</p></div>",
    );
    assert_eq!(
        answer(&d, CITES, "text:l1.xml"),
        "%(name = \"line\"; p = \"/section/poetry/stanza/line[1]\"; to = \"A note alone in a line.\"; at = 15)"
    );
    // under a reading that holds tokens, the line's last token
    assert_eq!(
        answer(
            &d,
            "*//*<noteref> | %(:name; t = ::; at = (-><note> | $-::at))",
            "corpus:l1.xml"
        ),
        "%(name = \"token\"; t = \"θεά\"; at = 15)"
    );
    // the milestone, alone in a line and between two lines
    for body in [
        "<l>Μῆνιν ἄειδε θεά</l><l><milestone unit=\"page\" n=\"5\"/></l><l>οὐλομένην</l>",
        "<l>Μῆνιν ἄειδε θεά</l><milestone unit=\"page\" n=\"5\"/><l>οὐλομένην</l>",
    ] {
        tei(
            &d,
            "l2.xml",
            &format!("<div><head>Ἰλιάς</head>\n<p>Prose before.</p><lg>{body}</lg></div>"),
        );
        assert_eq!(
            answer(
                &d,
                r"^\*<scheme>/* | %(:name; to = (->milestone::))",
                "lit:l2.xml"
            ),
            "%(name = \"5\"; to = \"οὐλομένην\")",
            "{body}"
        );
    }
    // LaTeX answers the same: before a line, in a stanza and at the
    // head of the next
    latex(
        &d,
        "v.tex",
        "Prose before.\n\n\\begin{verse}\n\
         \\footnote{A note alone in the first line.} \\\\\n\
         Sing, goddess, the wrath \\\\\n\
         of Achilles\\footnote{A note in a line.}\n\n\
         \\footnote{A note alone that opens a stanza.} \\\\\n\
         the son of Peleus\n\\end{verse}",
    );
    assert_eq!(
        answer(&d, CITES, "text:v.tex"),
        "%(name = \"poetry\"; p = \"/poetry\"; to = \"A note alone in the first line.\"; at = null)\n\
         %(name = \"line\"; p = \"/poetry/stanza[1]/line[2]\"; to = @(\"A note in a line.\"; \"A note \
         alone that opens a stanza.\"); at = @(11; 11))"
    );
}

/// `?milestones=inline`: the mark of a milestone that closes a
/// paragraph is written at the start of the next paragraph, with a
/// note between the two or with none (text B11: the note's body took
/// it).
#[test]
fn a_closing_milestones_mark_passes_a_notes_body() {
    let d = scratch("inline-marks");
    tei(
        &d,
        "c.xml",
        "<div><head>Κρίτων</head>\n<p>Τί τηνικάδε;<note>Σημείωσις.</note>\
         <milestone unit=\"section\" n=\"43c\"/></p><p>Πάνυ μὲν οὖν.</p></div>",
    );
    assert_eq!(
        answer(&d, "//paragraph::", "text:c.xml?milestones=inline"),
        "Τί τηνικάδε;\n[43c] Πάνυ μὲν οὖν."
    );
    assert_eq!(
        answer(&d, r"^\footnote::", "text:c.xml?milestones=inline"),
        "Σημείωσις."
    );
}

/// An anchor is a place in a block's text, "invisible, in flow
/// position" (Readings), and the writers print nothing of it. Since an
/// inline `id` in a run of bare text is an `anchor` node, `| markdown`
/// and `| html` wrote the id's own text as a paragraph under a list
/// item: `ae` after "Aeneid, by Virgil" (lang's finding on the pin
/// dev-d4aebc5a, 2026-12-18; the forms held here are 0.79.0's).
#[test]
fn an_anchor_is_written_by_no_serializer() {
    let dir = scratch("anchor-export");
    html(
        &dir,
        "page.html",
        "<h2 id=\"epics\">Epics</h2> <ul><li><i id=\"ae\">Aeneid</i>, by Virgil</li> \
         <li><a href=\"https://example.org/od\" id=\"od\">Odyssey</a></li> \
         <li><p>The <i id=\"ar\">Argonautica</i>, in a paragraph of its own.</p></li></ul>",
    );
    let section = "//section[::lemma = \"Epics\"]";
    assert_eq!(
        answer(&dir, &format!("{section} | markdown"), "text:page.html"),
        "## Epics\n\n- Aeneid, by Virgil\n- [Odyssey](https://example.org/od)\n\
         - The Argonautica, in a paragraph of its own."
    );
    assert_eq!(
        answer(&dir, &format!("{section} | html"), "text:page.html"),
        "<h2>Epics</h2>\n\n<ul>\n<li>Aeneid, by Virgil</li>\n\
         <li><a href=\"https://example.org/od\">Odyssey</a></li>\n\
         <li><p>The Argonautica, in a paragraph of its own.</p></li>\n</ul>"
    );
    // the nodes are there, and a reference to one resolves
    assert_eq!(answer(&dir, "//anchor @| count", "text:page.html"), "3");
}
