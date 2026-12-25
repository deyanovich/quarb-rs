//! PDFs assembled byte-by-byte in-test (offsets computed, xref
//! written by hand): the outline→section derivation with nesting
//! and front matter, exact-baseline line grouping, the boundary
//! rule at page+y, ToUnicode decoding, the no-outline page tree,
//! and the not-a-PDF refusal.

use quarb::QueryResult;
use quarb_text_pdf::parse;

/// Assemble a PDF from numbered object bodies (1-based,
/// contiguous), with a correct xref table and trailer.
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

fn values(model: &quarb_text_pdf::PdfText, q: &str) -> Vec<String> {
    match quarb::run(q, model).unwrap() {
        QueryResult::Values(vs) => vs.iter().map(|v| v.to_string()).collect(),
        QueryResult::Nodes(ns) => ns.iter().map(|n| model.locator(*n)).collect(),
    }
}

fn outlined() -> Vec<u8> {
    let c1 = stream(
        "BT /F1 12 Tf 1 0 0 1 72 760 Tm (Front matter) Tj \
         1 0 0 1 72 700 Tm (Emus advanced.) Tj \
         1 0 0 1 200 700 Tm (On the wheat.) Tj ET",
    );
    let c2 = stream("BT /F1 12 Tf 1 0 0 1 72 700 Tm (The gun jammed.) Tj ET");
    pdf(&[
        "<< /Type /Catalog /Pages 2 0 R /Outlines 8 0 R >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 5 0 R \
         /Resources << /Font << /F1 7 0 R >> >> >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 6 0 R \
         /Resources << /Font << /F1 7 0 R >> >> >>",
        &c1,
        &c2,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        "<< /Type /Outlines /First 9 0 R /Last 9 0 R >>",
        "<< /Title (The war) /Parent 8 0 R /Dest [3 0 R /XYZ 0 720 0] \
         /First 10 0 R /Last 10 0 R >>",
        "<< /Title (First attempt) /Parent 9 0 R /Dest [4 0 R /XYZ 0 720 0] >>",
    ])
}

#[test]
fn outline_sections_with_nesting_and_front_matter() {
    let m = parse(&outlined()).unwrap();
    assert_eq!(values(&m, "/section::lemma"), ["The war"]);
    assert_eq!(values(&m, "/section/section::lemma"), ["First attempt"]);
    // above the first destination = front matter, at the root
    assert_eq!(values(&m, "/line::"), ["Front matter"]);
    // two runs at the identical declared baseline are one line,
    // in x order
    assert_eq!(
        values(&m, r#"/section[::lemma = "The war"]/line::"#),
        ["Emus advanced. On the wheat."]
    );
    // the mention reading: a section mentions what its whole
    // subtree shows
    assert_eq!(
        values(&m, r#"//section[:: *= "jammed"]::lemma"#),
        ["The war", "First attempt"]
    );
    // geometry rides as adapter metadata
    assert_eq!(values(&m, "//line[:::y = 760_pt]:::page"), ["1"]);
}

#[test]
fn no_outline_reads_as_pages() {
    let c = stream("BT /F1 12 Tf 1 0 0 1 72 700 Tm (Only line) Tj ET");
    let m = parse(&pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
         /Resources << /Font << /F1 5 0 R >> >> >>",
        &c,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ]))
    .unwrap();
    assert_eq!(values(&m, "//section @| count"), ["0"]);
    assert_eq!(values(&m, "/page/line::"), ["Only line"]);
}

#[test]
fn tounicode_cmap_decodes() {
    let cmap = "/CIDInit /ProcSet findresource begin\n\
        begincmap\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n\
        2 beginbfchar\n<01> <0048>\n<02> <0069>\nendbfchar\nendcmap\nend";
    let cmap_stream = stream(cmap);
    let c = stream("BT /F1 12 Tf 1 0 0 1 72 700 Tm <0102> Tj ET");
    let m = parse(&pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
         /Resources << /Font << /F1 5 0 R >> >> >>",
        &c,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Custom /ToUnicode 6 0 R >>",
        &cmap_stream,
    ]))
    .unwrap();
    assert_eq!(values(&m, "//line::"), ["Hi"]);
}

#[test]
fn not_a_pdf_refuses() {
    assert!(parse(b"not a pdf at all").is_err());
}

/// Finding 20: an outline whose item points back at itself (or at
/// an ancestor) through `/First` or `/Next` is a loop; each object
/// is walked once, so the reading terminates with the sound part.
#[test]
fn a_self_referential_outline_terminates() {
    let c1 = stream("BT /F1 12 Tf 1 0 0 1 72 700 Tm (Only page.) Tj ET");
    let bytes = pdf(&[
        "<< /Type /Catalog /Pages 2 0 R /Outlines 4 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 6 0 R \
         /Resources << /Font << /F1 7 0 R >> >> >>",
        "<< /Type /Outlines /First 5 0 R /Last 5 0 R /Count 1 >>",
        "<< /Title (Loop) /Parent 4 0 R /Dest [3 0 R /XYZ 0 792 0] \
         /First 5 0 R /Next 5 0 R >>",
        &c1,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ]);
    let model = parse(&bytes).unwrap();
    assert_eq!(values(&model, "//section @| count"), ["1"]);
    assert_eq!(values(&model, "//section::lemma"), ["Loop"]);
}

/// The information dictionary is what the file declares about
/// itself (ruling 2026-11-14): the record `::head` on the document
/// node, each entry under the key the file writes, and the curated
/// core read by those keys. A file with no dictionary declares
/// nothing.
#[test]
fn the_information_dictionary_is_the_head() {
    let c1 = stream("BT /F1 12 Tf 1 0 0 1 72 700 Tm (Emus advanced.) Tj ET");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
         /Resources << /Font << /F1 5 0 R >> >> >>"
            .to_string(),
        c1,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        "<< /Title (The Emu War) /Author (W. Meredith) /Subject (A campaign of 1932) \
         /Keywords (emus, wheat; guns) /CreationDate (D:19321102093000+08'00') \
         /ModDate (D:1932) /Producer (a typewriter) >>"
            .to_string(),
    ];
    let bodies: Vec<&str> = objects.iter().map(String::as_str).collect();
    let mut bytes = pdf(&bodies);
    // the same file with the dictionary named in its trailer
    let text = String::from_utf8(bytes.clone()).unwrap();
    bytes = text
        .replace("/Root 1 0 R >>", "/Root 1 0 R /Info 6 0 R >>")
        .into_bytes();
    let m = parse(&bytes).unwrap();
    assert_eq!(values(&m, "::head:Title"), ["The Emu War"]);
    assert_eq!(values(&m, "::head:Producer"), ["a typewriter"]);
    assert_eq!(
        values(&m, "^ | %(::title; ::author; ::description; ::tags)"),
        [concat!(
            r#"%(title = "The Emu War"; author = "W. Meredith"; "#,
            r#"description = "A campaign of 1932"; tags = @("emus"; "wheat"; "guns"))"#
        )]
    );
    assert_eq!(values(&m, "::published"), ["1932-11-02T09:30:00+08:00"]);
    // a date that names a year and no more is that year, the
    // calendar period (it answered the first instant of the year,
    // a month and a day the file does not state)
    assert_eq!(values(&m, "::modified"), ["1932"]);
    assert_eq!(values(&m, "::modified | type"), ["period"]);
    assert_eq!(values(&m, "^ | (::head | keys | count)"), ["7"]);
    // no dictionary: nothing declared
    let bare = parse(&pdf(&bodies[..5])).unwrap();
    assert_eq!(values(&bare, "::head"), [""]);
    assert_eq!(values(&bare, "::title"), [""]);
}

/// A section's level answers at `::` as it does in every text
/// reading (the Readings call `::level` the alias of the text
/// model), and a node lists its own properties: a section its
/// heading, the document what its information dictionary says. (The
/// level answered at `:::` alone, and the default listed a node's
/// children as its properties: a section's record was `%(line =
/// null; section = null)`. The articles' review of 2026-11-26, A13.)
#[test]
fn a_sections_level_answers_at_the_double_colon() {
    let m = parse(&outlined()).unwrap();
    assert_eq!(
        values(&m, "//section | %(::lemma; ::level; l3 = :::level)"),
        [
            r#"%(lemma = "The war"; level = 1; l3 = 1)"#,
            r#"%(lemma = "First attempt"; level = 2; l3 = 2)"#
        ]
    );
    assert_eq!(
        values(&m, "//section | %"),
        [
            // (a section's text is its default projection, the
            // property with the empty name, first in the record: the
            // user's ruling of 2026-12-22 on the digests, AT3)
            "%(\"\" = \"Emus advanced. On the wheat.\nThe gun jammed.\"; lemma = \"The war\")",
            "%(\"\" = \"The gun jammed.\"; lemma = \"First attempt\")"
        ]
    );
    assert_eq!(values(&m, "//section[1] | :props"), [", lemma"]);
    // a line has its text alone, and a file with no information
    // dictionary declares nothing beside the document's
    assert_eq!(values(&m, "/line | %"), [r#"%("" = "Front matter")"#]);
    assert_eq!(
        values(&m, "^ | %"),
        ["%(\"\" = \"Front matter\nEmus advanced. On the wheat.\nThe gun jammed.\")"]
    );
}
