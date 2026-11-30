//! The declared structural subset over hand-written LaTeX: declared
//! sectioning, the at-callout footnote convention normalized to
//! document-end bodies, explicit-number footnotemark/footnotetext
//! pairing, quotes, lists, verbatim, comments, and the
//! unwrap-vs-drop prose rules.

use quarb::QueryResult;
use quarb_text_latex::parse;

fn values(model: &quarb_text::TextModel, q: &str) -> Vec<String> {
    match quarb::run(q, model).unwrap() {
        QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| model.locator(*n)).collect(),
    }
}

const DOC: &str = r#"\documentclass{article}
\usepackage{hyperref}
\title{The Emu War}

\begin{document}
\section{The war}\label{sec:war}

Emus \emph{advanced} on the wheat.\footnote{Twenty thousand of
them.} % a comment
The gunners followed.

\subsection{First attempt}

The \texttt{Lewis gun} jammed.\footnote{At Campion, November
1932.}

\begin{quote}
They can face machine guns.
\end{quote}

\begin{itemize}
\item alpha
\item beta
\end{itemize}

\begin{verbatim}
qua '//section' war.tex
\end{verbatim}

See section~\ref{sec:war}.
\end{document}
"#;

#[test]
fn declared_sections_nest() {
    let m = parse(DOC);
    assert_eq!(values(&m, "/section::lemma"), ["The war"]);
    assert_eq!(values(&m, "/section/section::lemma"), ["First attempt"]);
}

#[test]
fn prose_reads_clean() {
    let m = parse(DOC);
    // \emph unwraps, the comment vanishes, the callout leaves no
    // marker, the soft-wrapped sentence joins.
    assert_eq!(
        values(&m, r#"//section[::lemma = "The war"]/paragraph[1]::"#),
        ["Emus advanced on the wheat. The gunners followed."]
    );
    // \ref keeps its key as written; \label vanished.
    assert_eq!(
        values(&m, r#"//paragraph[:: *= "sec:war"]::"#),
        ["See section sec:war."]
    );
}

#[test]
fn footnotes_are_the_apparatus() {
    let m = parse(DOC);
    // two notes: a note is one node, its body, and //footnote
    // gathers the two
    assert_eq!(values(&m, "*//footnote @| count"), ["2"]);
    // the callout is the edge from its paragraph to its note
    assert_eq!(
        values(
            &m,
            r#"//section[::lemma = "The war"]/paragraph->footnote::"#
        ),
        ["Twenty thousand of them."]
    );
    // print order names the onyms
    assert_eq!(values(&m, "*//*<note>::onym"), ["1", "2"]);
    // which paragraph cites note 2 — the citation walk
    assert_eq!(
        values(&m, r#"*//*<note>[::onym = "2"]<-footnote::"#),
        ["The Lewis gun jammed."]
    );
    assert_eq!(values(&m, "//*<undef-ref> @| count"), ["0"]);
}

#[test]
fn quote_list_verbatim() {
    let m = parse(DOC);
    assert_eq!(
        values(&m, "//blockquote::"),
        ["They can face machine guns."]
    );
    assert_eq!(values(&m, "//unordered-item::"), ["alpha", "beta"]);
    assert_eq!(values(&m, "//verbatim::"), ["qua '//section' war.tex"]);
}

#[test]
fn footnotemark_pairs_by_number() {
    let m = parse(
        r#"\section{S}
One.\footnotemark[7] Two.

\footnotetext[7]{The seventh.}"#,
    );
    assert_eq!(values(&m, "//*<deixis>->footnote::"), ["The seventh."]);
    assert_eq!(values(&m, "*//*<note>::onym"), ["7"]);
}

/// A mark whose note is missing is no node and no edge: the place
/// it stands at wears the traits of a note's reference with `undef-`
/// before each, and none of the plain ones (the user's rulings of
/// 2026-11-27: "I don't see the point in representing a ref with no
/// edge"; "simply prefix with undef-"). It was a `footnote` node in
/// its paragraph wearing `<deixis>` and `<dangling>`.
#[test]
fn an_undefined_mark_lints() {
    let m = parse(r#"\section{S} Text.\footnotemark[9]"#);
    assert_eq!(values(&m, "//*<undef-noteref> | :name"), ["paragraph"]);
    assert_eq!(values(&m, "//*<undef-deixis> @| count"), ["1"]);
    assert_eq!(values(&m, "//*<undef-ref>::"), ["Text."]);
    // no node stands for it, and the paragraph cites no note
    assert_eq!(values(&m, "*//footnote @| count"), ["0"]);
    assert_eq!(values(&m, "//paragraph/* @| count"), ["0"]);
    assert_eq!(values(&m, "//*<noteref> @| count"), ["0"]);
    assert_eq!(values(&m, "//*<deixis> @| count"), ["0"]);
    assert_eq!(values(&m, "//*<ref> @| count"), ["0"]);
    assert_eq!(values(&m, "//paragraph->* @| count"), ["0"]);
}

#[test]
fn endnotes_are_their_own_family() {
    let m = parse(
        r#"\section{S}
The plan.\endnote{Filed with the ministry.} The field.\footnote{At Campion.}

\theendnotes"#,
    );
    // one note per family
    assert_eq!(values(&m, "*//endnote @| count"), ["1"]);
    assert_eq!(values(&m, "*//footnote @| count"), ["1"]);
    // the edge carries the family name
    assert_eq!(
        values(&m, "//*<deixis>->endnote::"),
        ["Filed with the ministry."]
    );
    // families keep separate counters: both onyms are "1"
    assert_eq!(values(&m, "*//*<note>::onym"), ["1", "1"]);
    // <note> marks the bodies — one per family here
    assert_eq!(values(&m, "*//*<note> @| count"), ["2"]);
}

#[test]
fn index_marks_are_declared_anchors() {
    let m = parse(
        r#"\section{The war}
Emus\index{emu} advanced.\index{wheat districts|textbf}

More prose.\index{gun!Lewis}"#,
    );
    // marks in flow position: terms as written, `|...` directives
    // stripped, `!` subentries kept
    assert_eq!(
        values(&m, "//index-mark::term"),
        ["emu", "wheat districts", "gun!Lewis"]
    );
    // invisible in the surrounding prose
    assert_eq!(values(&m, "/section/paragraph[1]::"), ["Emus advanced."]);
}

#[test]
fn nested_lists_close_their_own_items() {
    // A nested enumerate inside an itemize item must not eat the
    // outer item's close — the section AFTER the lists proves the
    // container stack fully unwound (the spec.tex regression).
    let m = parse(
        r#"\section{A}
\begin{itemize}
\item outer
\begin{enumerate}
\item inner
\end{enumerate}
\item outer two
\end{itemize}

\section{B}

After."#,
    );
    assert_eq!(values(&m, "//section::lemma"), ["A", "B"]);
    assert_eq!(
        values(&m, "//unordered-item::"),
        ["outer\ninner", "outer two"]
    );
    assert_eq!(values(&m, "//ordered-item::"), ["inner"]);
    assert_eq!(
        values(&m, r#"//section[::lemma = "B"]/paragraph::"#),
        ["After."]
    );
}

#[test]
fn verb_is_inline_verbatim() {
    // \verb's payload is copied as authored — a $, %, or brace
    // inside must not derail the scan (the spec.tex regression:
    // \verb|$_| opened a math scan that ate the next heading).
    let m = parse(
        r#"\section{A}
The topic is \verb|$_| in Perl style. Also \verb!50%! and
\verb+a{b+ survive.

\section{B}

After."#,
    );
    assert_eq!(values(&m, "//section::lemma"), ["A", "B"]);
    assert_eq!(
        values(&m, "/section[1]/paragraph::"),
        ["The topic is $_ in Perl style. Also 50% and a{b survive."]
    );
}

#[test]
fn escaped_dollar_inside_math_does_not_close_it() {
    // $\$*1, \$*2$ — the \$ inside math must not end the math
    // scan (the spec.tex regression: parity flipped and the next
    // heading was eaten).
    let m = parse(
        r#"\section{A}
Trace references $\$$1, \$$2$ name expressions.

\section{B}

After."#,
    );
    assert_eq!(values(&m, "//section::lemma"), ["A", "B"]);
}

#[test]
fn sidenotes_are_footnotes_in_the_margin() {
    // Placement is presentation: \sidenote joins the footnote
    // family (shared counter and namespace); the declared
    // spelling survives as :::form = "margin" on the note.
    let m = parse(
        r#"\section{S}
The war began.\footnote{In October.} It went
badly.\sidenote{By November it was over.}"#,
    );
    assert_eq!(values(&m, "*//footnote @| count"), ["2"]);
    assert_eq!(values(&m, "*//*<note>::onym"), ["1", "2"]);
    assert_eq!(
        values(&m, r#"*//*<note>[:::form = "margin"]::"#),
        ["By November it was over."]
    );
    assert_eq!(
        values(&m, r#"//*<noteref>->footnote[:::form = "margin"]::"#),
        ["By November it was over."]
    );
    // the plain footnote carries no form
    assert_eq!(values(&m, "*//*<note>[:::form] @| count"), ["1"]);
}

#[test]
fn margin_content_is_the_aside_family() {
    // \marginpar and \marginnote are unnumbered anchored content
    // — litogramma's aside: deixis at the flow point, body at
    // the document end, ->aside edge, and NO <note> (content,
    // not apparatus).
    let m = parse(
        r#"\section{S}
The advance stalled.\marginpar{See the map.}

A second push.\marginnote{Contested figure.}[2mm]"#,
    );
    assert_eq!(values(&m, "//aside @| count"), ["2"]);
    assert_eq!(
        values(&m, "//*<asideref> | :name"),
        ["paragraph", "paragraph"]
    );
    assert_eq!(values(&m, "//*<noteref> @| count"), ["0"]);
    assert_eq!(
        values(&m, "//*<deixis>->aside::"),
        ["See the map.", "Contested figure."]
    );
    // which paragraph does the first aside annotate — bodies
    // sit at the document root, anchors in the flow
    assert_eq!(
        values(&m, r#"/aside[::onym = "1"]<-aside::"#),
        ["The advance stalled."]
    );
    assert_eq!(values(&m, "*//*<note> @| count"), ["0"]);
    assert_eq!(values(&m, "//*<undef-ref> @| count"), ["0"]);
}

#[test]
fn verse_environment_lowers_to_the_verse_vocabulary() {
    let m = parse(
        r#"\section{Ode on Solitude}
\begin{verse}
Happy the man, whose wish && care \\
A few \emph{paternal} acres bound,

Content to breathe his native air, \\
In his own ground.
\end{verse}"#,
    );
    assert_eq!(values(&m, "//poetry @| count"), ["1"]);
    assert_eq!(values(&m, "//stanza @| count"), ["2"]);
    assert_eq!(
        values(&m, "//line[::taxis = 2]::"),
        ["A few paternal acres bound,"]
    );
    assert_eq!(values(&m, "//line[::taxis = 4]::"), ["In his own ground."]);
}

/// A callout keeps its place: the number of characters of its
/// block's prose before it, as a token's offsets and `substr` count
/// (the user's words of 2026-11-27: "The offset is necessary to show
/// the exact location within the line or paragraph, just make sure
/// it is the same offset that substr uses"). White space the source
/// doubles or breaks over lines is folded before the count. A callout
/// in a line of verse is the line's (it was the verse block's, which
/// has no text of its own to stand in).
#[test]
fn a_callout_keeps_its_place_in_characters() {
    let m = parse(
        r#"\section{Ἰλιάς}
Μῆνιν  ἄειδε\footnote{On the wrath.} θεὰ
Πηληϊάδεω\footnotemark[7] Ἀχιλῆος.
\footnotetext[7]{The son of Peleus.}

\begin{itemize}
\item οὐλομένην\endnote{Accursed.}, ἣ μυρί᾽ Ἀχαιοῖς
\end{itemize}

\begin{verse}
Мой дядя\footnotemark[8] самых честных правил, \\
Когда не в шутку\footnotemark[9] занемог,
\end{verse}
\footnotetext[8]{My uncle.}
\footnotetext[9]{In earnest.}"#,
    );
    assert_eq!(
        values(
            &m,
            "//*<deixis> | .from(:name) | ->* | %(k = :name; ::onym; at = $-::at; $.from)"
        ),
        [
            r#"%(k = "footnote"; onym = "1"; at = 11; from = "paragraph")"#,
            r#"%(k = "footnote"; onym = "7"; at = 25; from = "paragraph")"#,
            r#"%(k = "endnote"; onym = "1"; at = 9; from = "unordered-item")"#,
            r#"%(k = "footnote"; onym = "8"; at = 8; from = "line")"#,
            r#"%(k = "footnote"; onym = "9"; at = 16; from = "line")"#,
        ]
    );
    assert_eq!(
        values(
            &m,
            "//*<deixis> | .t(::) | ->* | .at($-::at) | $.t | substr(..($.at))"
        ),
        [
            "Μῆνιν ἄειδε",
            "Μῆνιν ἄειδε θεὰ Πηληϊάδεω",
            "οὐλομένην",
            "Мой дядя",
            "Когда не в шутку",
        ]
    );
    assert_eq!(values(&m, "//*<undef-ref> @| count"), ["0"]);
}

/// A note written inside a heading is kept: its callout stands in
/// the heading at its place, its body with the others, numbered with
/// them. (The heading was stripped of its markup and the note with
/// it: the document had no such note at all. Lang's finding of
/// 2026-11-27, on 0.74.0 too.)
#[test]
fn a_note_in_a_heading_is_kept() {
    let m = parse(
        r#"\section{Catalogue\footnote{A note on the heading.} of ships}
Sing, goddess, the wrath\footnote{A note on the paragraph.} of Achilles."#,
    );
    assert_eq!(values(&m, "//section::lemma"), ["Catalogue of ships"]);
    assert_eq!(
        values(&m, "*//footnote | %(::onym; t = ::)"),
        [
            r#"%(onym = "1"; t = "A note on the heading.")"#,
            r#"%(onym = "2"; t = "A note on the paragraph.")"#,
        ]
    );
    assert_eq!(
        values(
            &m,
            "//*<noteref> | .from(:name) | ->footnote | %(::onym; at = $-::at; $.from)"
        ),
        [
            r#"%(onym = "1"; at = 9; from = "section")"#,
            r#"%(onym = "2"; at = 24; from = "paragraph")"#,
        ]
    );
    assert_eq!(values(&m, "//*<undef-ref> @| count"), ["0"]);
}

/// What a note's text holds is kept: a citation, a reference, an
/// index mark, a note of its own. (The body was stripped of its
/// markup: a `\cite` written in a `\footnote` was no `cit` at all,
/// and its entry was listed as cited by nothing. Lang's finding of
/// 2026-11-27, on 0.74.0 too.) They stand in the note, outside the
/// tree with it: `*//cit` reaches them, `//cit` the text's alone.
#[test]
fn a_notes_text_keeps_its_marks() {
    let m = parse(
        r#"\section{Ships}\label{sec:ships}

Homer counts the ships \cite{homer}.\footnote{Herodotus counts otherwise
\cite{herodotus}, see \ref{sec:ships}\index{Herodotus} and a second
opinion.\footnote{A note in a note.}}

\begin{thebibliography}{9}
\bibitem{homer} Homer. \emph{The Iliad}.
\bibitem{herodotus} Herodotus. \emph{The Histories}.
\bibitem{hesiod} Hesiod. \emph{Theogony}.
\end{thebibliography}"#,
    );
    assert_eq!(values(&m, "//cit::target"), ["homer"]);
    assert_eq!(values(&m, "*//cit::target"), ["homer", "herodotus"]);
    assert_eq!(values(&m, "//bib[!<-cit]::onym"), ["hesiod"]);
    assert_eq!(
        values(&m, "*//footnote[1]//cit | %(::target; to = (->cit::onym))"),
        [r#"%(target = "herodotus"; to = "herodotus")"#]
    );
    assert_eq!(
        values(&m, "*//footnote[1]//ref | %(::target; to = (->ref::lemma))"),
        [r#"%(target = "sec:ships"; to = "Ships")"#]
    );
    assert_eq!(values(&m, "*//index-mark::term"), ["Herodotus"]);
    // the note in the note: numbered after it, cited from inside it
    // (a key is kept in the prose, as a paragraph keeps it)
    assert_eq!(
        values(&m, "*//footnote | %(::onym; t = ::)"),
        [
            r#"%(onym = "1"; t = "Herodotus counts otherwise herodotus, see sec:ships and a second opinion.")"#,
            r#"%(onym = "2"; t = "A note in a note.")"#,
        ]
    );
    assert_eq!(
        values(
            &m,
            "*//footnote[1]//*<noteref> | .from(:name) | ->footnote | %(::onym; $.from)"
        ),
        [r#"%(onym = "2"; from = "paragraph")"#]
    );
    assert_eq!(values(&m, "*//*<undef-ref> @| count"), ["0"]);
}

/// A note written on a bibliography entry is the entry's (the
/// user's word of 2026-11-27 on a callout's edge, "Perhaps that
/// should be a general rule": never a neighbouring block). It was
/// filed on the paragraph before the bibliography, at a place read
/// there.
#[test]
fn a_note_on_a_bibliography_entry_is_the_entrys() {
    let m = parse(
        r#"First paragraph \cite{homer}.

\begin{thebibliography}{9}
\bibitem{homer} Homer. \emph{The Iliad}.\footnote{A note on an entry.}
\bibitem{hesiod} Hesiod. \emph{Theogony}.
\end{thebibliography}"#,
    );
    assert_eq!(
        values(
            &m,
            "//*<noteref> | .from(:name) | .text(::) | ->footnote | %($.from; $.text; at = $-::at)"
        ),
        [r#"%(from = "bib"; text = "Homer. The Iliad."; at = null)"#]
    );
    assert_eq!(values(&m, "//bib<noteref>::onym"), ["homer"]);
    assert_eq!(values(&m, "//paragraph<noteref> @| count"), ["0"]);
}

/// `:::offset` on a node and `$-::offset` on a callout's edge: the
/// byte of the source each starts at (the user's words of 2026-11-27:
/// "We should have adapters provide ::offset where possible, if not,
/// ::offset is null"). A section and a note at their commands, a
/// paragraph at what first writes into it, a list, an item, a
/// quotation, a code block and a bibliography entry at theirs. What
/// is read from a command's argument (a note written in a heading, a
/// note's own paragraph) knows no place.
#[test]
fn a_node_says_where_it_starts_in_the_source() {
    let source = "\\documentclass{article}\n\\begin{document}\n\
\\section{Catalogue\\footnote{On the heading.} of ships}\n\n\
Sing, goddess\\footnote{The Muse.}, the wrath.\n\n\
\\emph{Many} souls it sent.\n\n\
\\begin{itemize}\n\\item Ajax brought twelve.\n\
\\item Achilles\\footnote{The son of Peleus.} brought fifty.\n\\end{itemize}\n\n\
\\begin{quote}\nQuoted text.\n\\end{quote}\n\n\
\\begin{verbatim}\ncode\n\\end{verbatim}\n\n\
\\begin{thebibliography}{9}\n\\bibitem{homer} Homer. \\emph{The Iliad}.\n\\end{thebibliography}\n\
\\end{document}\n";
    let at = |needle: &str| source.find(needle).unwrap();
    let m = parse(source);
    let offset = |query: &str| values(&m, &format!("{query} | %(o = :::offset)"));
    let says = |n: usize| vec![format!("%(o = {n})")];
    assert_eq!(offset("//section"), says(at("\\section")));
    assert_eq!(offset("/section/paragraph[1]"), says(at("Sing, goddess")));
    assert_eq!(offset("/section/paragraph[2]"), says(at("\\emph{Many}")));
    assert_eq!(offset("//unordered-list"), says(at("\\begin{itemize}")));
    assert_eq!(offset("//unordered-item[2]"), says(at("\\item Achilles")));
    assert_eq!(offset("//blockquote"), says(at("\\begin{quote}")));
    assert_eq!(offset("//verbatim"), says(at("\\begin{verbatim}")));
    assert_eq!(offset("//bib"), says(at("\\bibitem")));
    // the notes, each where it is written; the one in the heading
    // and every note's own paragraph know none
    assert_eq!(
        values(&m, "*//footnote | %(::onym; o = :::offset)"),
        [
            r#"%(onym = "1"; o = null)"#.to_string(),
            format!(r#"%(onym = "2"; o = {})"#, at("\\footnote{The Muse.}")),
            format!(r#"%(onym = "3"; o = {})"#, at("\\footnote{The son")),
        ]
    );
    assert_eq!(
        values(&m, "*//footnote/paragraph | %(o = :::offset) @| unique"),
        ["%(o = null)"]
    );
    // a callout's edge: its place in the block, and in the source
    assert_eq!(
        values(
            &m,
            "//*<noteref> | .from(:name) | ->footnote | %($.from; at = $-::at; off = $-::offset)"
        ),
        [
            r#"%(from = "section"; at = 9; off = null)"#.to_string(),
            format!(
                r#"%(from = "paragraph"; at = 13; off = {})"#,
                at("\\footnote{The Muse.}")
            ),
            format!(
                r#"%(from = "unordered-item"; at = 8; off = {})"#,
                at("\\footnote{The son")
            ),
        ]
    );
}

/// A note written as a block by itself, between two blank lines,
/// closes the block before it (the user's ruling of 2026-11-27, the
/// Readings: "its edge leaves that block's last token, or the block
/// where the reading holds no tokens, and its at is the length of the
/// block's prose"). It was filed on that block with no place.
#[test]
fn a_note_alone_closes_the_block_before_it() {
    const EDGE: &str =
        "//*<noteref> | .from(:name) | .text(::) | ->footnote | %($.from; $.text; at = $-::at)";
    let source = r#"\section{Ships}

First paragraph ends here.

\footnote{A note between the blocks.}

Second paragraph starts here.

\begin{itemize}
\item Ajax brought twelve.

\footnote{A note alone in an item, after its text.}
\item\footnote{A note that opens an item.} Achilles brought fifty.
\end{itemize}"#;
    let m = parse(source);
    assert_eq!(
        values(&m, EDGE),
        [
            r#"%(from = "paragraph"; text = "First paragraph ends here."; at = 26)"#,
            r#"%(from = "unordered-item"; text = "Ajax brought twelve."; at = 20)"#,
            r#"%(from = "unordered-item"; text = "Achilles brought fifty."; at = 0)"#,
        ]
    );
    let mut m = parse(source);
    m.tokenize();
    assert_eq!(
        values(&m, EDGE),
        [
            r#"%(from = "token"; text = "."; at = 26)"#,
            r#"%(from = "token"; text = "."; at = 20)"#,
            r#"%(from = "token"; text = "Achilles"; at = 0)"#,
        ]
    );
}

#[test]
fn multibyte_prose_survives() {
    // The scanner pushed bytes as chars, Latin-1-izing UTF-8 —
    // curly quotes and Greek in free prose mangled (found by the
    // Iliad fixtures: "unnumber’d", χραισμεῖν).
    let m = parse("\\section{S}\nOf χραισμεῖν, Buttmann observes “it helps thee not”.");
    assert_eq!(
        values(&m, "/section/paragraph::"),
        ["Of χραισμεῖν, Buttmann observes “it helps thee not”."]
    );
}

#[test]
fn citations_and_the_bibliography() {
    let m = quarb_text_latex::parse(
        r"\section{Intro}
Knuth said so \cite{knuth84}, twice \citep{knuth84,lamport94},
with a pinpoint \cite[ch.~3]{knuth84} and natbib's two
optionals \citet[see][p.~7]{lamport94}.

\begin{thebibliography}{99}
\bibitem{knuth84} Donald E. Knuth. \emph{The TeXbook}. 1984.
\bibitem{lamport94} Leslie Lamport. LaTeX. 1994.
\bibitem{unused00} Nobody. Never cited. 2000.
\end{thebibliography}
",
    );
    // The mark projects its raw key; \citep{a,b} is two marks.
    assert_eq!(
        values(&m, "//cit::"),
        ["knuth84", "knuth84", "lamport94", "knuth84", "lamport94"]
    );
    // A locator rides the mark as written (ties as spaces); of
    // natbib's two optionals the second is the locator.
    assert_eq!(values(&m, "//cit[::locator]::locator"), ["ch. 3", "p. 7"]);
    assert_eq!(values(&m, "//cit[!::locator] @| count"), ["3"]);
    // The arrow lands on the entry; its projection is the full
    // reference text, plain.
    // (cited twice: one thread per citing arrival)
    assert_eq!(
        values(&m, r#"//cit[::target = "lamport94"]--> ::"#),
        [
            "Leslie Lamport. LaTeX. 1994.",
            "Leslie Lamport. LaTeX. 1994."
        ]
    );
    // The reference traits (ruling 2026-11-27): a citation mark is a
    // `<siglum>`, and wears `<ref>` as everything does that points
    // away from the text; `//ref` stays the mentions alone, a name
    // being no trait.
    assert_eq!(values(&m, "//*<siglum> @| count"), ["5"]);
    assert_eq!(values(&m, "//cit<ref> @| count"), ["5"]);
    assert_eq!(values(&m, "//ref @| count"), ["0"]);
    // The two linters: uncited entries, dangling citations.
    assert_eq!(values(&m, "//bib[!<-cit]::onym"), ["unused00"]);
    assert_eq!(values(&m, "//cit[!:::resolved] @| count"), ["0"]);
    // Citation keys are their own namespace: a \ref to a bib key
    // does not resolve (LaTeX's \newlabel vs \bibcite).
    let m2 = quarb_text_latex::parse("\\section{A}\\label{knuth84}\nSee \\cite{knuth84}.\n");
    assert_eq!(values(&m2, "//cit[!:::resolved] @| count"), ["1"]);
}

/// Finding 22: the scanner walks bytes but never splits a
/// character — an escaped multibyte character and a multibyte
/// `\verb` delimiter both come through whole.
#[test]
fn multibyte_characters_are_never_split() {
    let m = parse("\\section{x}\n\nA \\ё b and \\verb§c d§ e.\n");
    assert_eq!(values(&m, "//paragraph::"), ["A ё b and c d e."]);
}

/// `\title`, `\author` and `\date` are what the source declares
/// about itself (ruling 2026-11-14): the record `::head` on the
/// document node, under the commands' names, and no part of the
/// text. The title read as a paragraph of front matter.
#[test]
fn the_title_commands_are_the_head() {
    let m = quarb_text_latex::parse(
        r#"\documentclass{article}
\title{The \emph{Emu} War}
\author{W. Meredith}
\date{1932-11-02}
\begin{document}
\maketitle
\section{The war}
Emus advanced on the wheat.
\end{document}
"#,
    );
    let on = |q: &str| match quarb::run(q, &m).unwrap() {
        quarb::QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        quarb::QueryResult::Nodes(ns) => ns.iter().map(|n| m.locator(*n)).collect(),
    };
    assert_eq!(
        on("::head"),
        [r#"%(title = "The Emu War"; author = "W. Meredith"; date = "1932-11-02")"#]
    );
    assert_eq!(
        on("^ | %(::title; ::author; ::published)"),
        [r#"%(title = "The Emu War"; author = "W. Meredith"; published = 1932-11-02)"#]
    );
    assert_eq!(on("//paragraph::"), ["Emus advanced on the wheat."]);
    // a source that declares nothing, and a date that is no date
    let bare = quarb_text_latex::parse("\\date{\\today}\nText.\n");
    assert_eq!(
        quarb_text_latex::head("\\date{\\today}\nText.\n")
            .declared
            .len(),
        0
    );
    assert!(bare.head_meta().title.is_none());
}
