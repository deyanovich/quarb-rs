//! What the web level computes of a page is an annotation: its three
//! degrees and the count of its dead links, which the other pages of
//! the crawl give it, and its rank, which an iteration computes (the
//! user's ruling of 2026-12-23 on L116: "(b) - the annotation belongs
//! in :::, so my understanding of this solution is that we simply
//! remove the :: alias for those"). They are read at `:::` alone, and
//! a page's record, its `:props` and its digests hold the page's own
//! data. Through 0.79 they were properties: a page's digest then
//! moved with the extent of the crawl, and with any release that
//! computed the rank otherwise in its last digit. A query that still
//! reads one at `::` is told where it went. The level's depth stays a
//! property until it has a name at `:::`.
//!
//! Every text held here is what the tool printed.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-measures-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("site/canti")).unwrap();
    std::fs::write(
        dir.join("site/index.html"),
        "<!doctype html><html><head><title>Commedia</title></head><body><h1>Commedia</h1>\
         <p><a href=\"canti/inferno.html\">Inferno</a> <a href=\"canti/lost.html\">Lost</a></p>\
         </body></html>\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("site/canti/inferno.html"),
        "<!doctype html><html><head><title>Inferno</title></head><body><p>Nel mezzo del \
         cammin. <a href=\"../index.html\">Commedia</a></p></body></html>\n",
    )
    .unwrap();
    dir
}

/// Standard output without its last line end, standard error
/// trimmed, and whether the run succeeded.
fn qua(dir: &Path, query: &str) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .current_dir(dir)
        .args([query, "web:site"])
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

/// The answer of a run that said nothing.
fn quiet(dir: &Path, query: &str) -> String {
    let (out, err, good) = qua(dir, query);
    assert!(good, "{query}: {err}");
    assert_eq!(err, "", "{query}");
    out
}

#[test]
fn a_pages_measures_are_annotations() {
    let d = fixture("page");
    let index = r#"//page[::path = "index.html"]"#;
    // the page's own data, the measures none of it
    assert_eq!(
        quiet(&d, &format!("{index} | :props")),
        "@(::''; ::title; ::href; ::path)"
    );
    // read at `:::`
    assert_eq!(
        quiet(
            &d,
            &format!(
                "{index} | %(i = :::in-degree; o = :::out-degree; m = :::mutual-degree; red = \
                 :::redlinks; ranked = (:::pagerank > 0))"
            )
        ),
        "%(i = 1; o = 1; m = 1; red = 1; ranked = true)"
    );
    // in a condition and as a sort's key, as the properties were
    assert_eq!(quiet(&d, "//page[:::redlinks > 0]::path"), "index.html");
    assert_eq!(
        quiet(&d, "//page @| top(1; :::in-degree) | ::path @| count"),
        "1"
    );
    // a read of 0.79 at `::`: null, and told where the name went
    let (out, err, good) = qua(&d, "//page::pagerank");
    assert!(good, "{err}");
    assert_eq!(out, "null\nnull");
    assert_eq!(
        err,
        "warning UNKNOWN_PROPERTY (::pagerank): none of the 2 nodes read has the property \
         'pagerank'; their properties: title, href, path; the web level's 'pagerank' is \
         an annotation since 0.80: ':::pagerank'. Spell it another way: qua man UNKNOWN_PROPERTY"
    );
    // A page's depth in its site is an annotation under a name of its
    // own (the user's ruling of 2026-12-23 on L120, "agreed, (a)"):
    // `:::site-depth`, where the core's `:depth` counts from the
    // arbor's root. The property `depth` of 0.79 is told where it
    // went, as the measures are.
    assert_eq!(
        quiet(
            &d,
            "//page | %(::path; site = :::site-depth; arbor = :depth)"
        ),
        "%(path = \"index.html\"; site = 1; arbor = 4)\n\
         %(path = \"canti/inferno.html\"; site = 2; arbor = 5)"
    );
    assert_eq!(quiet(&d, "//page[:::site-depth = 1] @| count"), "1");
    let (out, err, good) = qua(&d, "//page::depth");
    assert!(good, "{err}");
    assert_eq!(out, "null\nnull");
    assert_eq!(
        err,
        "warning UNKNOWN_PROPERTY (::depth): none of the 2 nodes read has the property \
         'depth'; their properties: title, href, path; the web level's 'depth' is an \
         annotation since 0.80: ':::site-depth'. Spell it another way: qua man UNKNOWN_PROPERTY"
    );
    let _ = std::fs::remove_dir_all(&d);
}
