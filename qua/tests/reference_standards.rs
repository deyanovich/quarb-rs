//! Two more reference standards, `din1505` and `iso690` (the user's
//! word of 2026-12-03: "yes, add iso690 and din1505 for 0.77"),
//! built from the Readings' section "Reference Lists Written to a
//! Standard" at its draft 19: the command, the mount option, and
//! what each refuses.
//!
//! DIN 1505-2 puts a colon after the responsible party and a spaced
//! colon between place and publisher. ISO 690 ends each element in
//! a full stop. Neither is guessed from the text: each tag reads its
//! one grammar, and a text of the other is null.

use std::path::{Path, PathBuf};

const FAUST: &str = "Goethe, Johann Wolfgang von: Faust. Tübingen : Cotta, 1808";
const CANDIDE: &str = "VOLTAIRE. Candide, ou l'Optimisme. Genève : Cramer, 1759.";

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-refstd-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // a German list by DIN 1505-2
    std::fs::write(
        dir.join("quellen.md"),
        format!(
            "# Quellen\n\nDer Rahmen ist Goethe [1, S. 12]; die Reise ist Dante [2].\n\n\
             ## Literatur\n\n\
             1. {FAUST}\n\
             2. Alighieri, Dante: La divina commedia. Rom : Fulgoni, 1791\n"
        ),
    )
    .unwrap();
    // a French list by ISO 690
    std::fs::write(
        dir.join("sources.md"),
        format!(
            "# Sources\n\nLe cadre est Voltaire [1, p. 12] ; le voyage est Dante [2].\n\n\
             ## Références\n\n\
             1. {CANDIDE}\n\
             2. ALIGHIERI, Dante. La divina commedia. Rome : Fulgoni, 1791.\n"
        ),
    )
    .unwrap();
    dir
}

/// `qua` over the given operands: success, standard output with its
/// lines joined, standard error.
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
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .replace('\n', " "),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    )
}

fn ok(dir: &Path, operands: &[&str]) -> String {
    let (ok, out, err) = qua(dir, operands);
    assert!(ok, "{operands:?}: {err}");
    assert_eq!(err, "", "{operands:?}");
    out
}

/// The Readings' own two examples, each under its standard.
#[test]
fn the_command_reads_each_standard() {
    let d = fixture("command");
    let fields = "%(:author; :title; :address; :publisher; :year; :genus)";
    assert_eq!(
        ok(&d, &[&format!("= '{FAUST}' | bibref(din1505) | {fields}")]),
        r#"%(author = "Goethe, Johann Wolfgang von"; title = "Faust"; address = "Tübingen"; publisher = "Cotta"; year = "1808"; genus = "book")"#
    );
    assert_eq!(
        ok(
            &d,
            &[&format!(r#"= "{CANDIDE}" | bibref(iso690) | {fields}"#)]
        ),
        r#"%(author = "VOLTAIRE"; title = "Candide, ou l'Optimisme"; address = "Genève"; publisher = "Cramer"; year = "1759"; genus = "book")"#
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// None is guessed from the text: an entry of the one grammar is
/// null under the other, and a tag the build does not carry is
/// refused, naming the six it does.
#[test]
fn no_standard_is_guessed() {
    let d = fixture("guess");
    assert_eq!(ok(&d, &[&format!("= '{FAUST}' | bibref(iso690)")]), "null");
    assert_eq!(
        ok(&d, &[&format!(r#"= "{CANDIDE}" | bibref(din1505)"#)]),
        "null"
    );
    let (ok_, out, err) = qua(&d, &["= 'x' | bibref(apa)"]);
    assert!(!ok_ && out.is_empty(), "{out}");
    assert_eq!(
        err,
        "error REFUSED (query): refused: bibref: unknown standard \"apa\" — \
         this build reads gost, gb7714, din1505, iso690, cmos, ams"
    );
    let (ok_, _, err) = qua(&d, &["//bib @| count", "text:quellen.md?references=apa"]);
    assert!(!ok_);
    assert_eq!(
        err,
        "error SYNTAX (mount): parse error: references=apa — references= takes gost, gb7714, \
         din1505, iso690, cmos, ams"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The mount option lowers a list of either standard to `bib` nodes
/// and resolves the prose's bracketed citations against it, the
/// pinpoint after the comma in the list's own language (`S. 12`,
/// `p. 12`). A list of the other standard lowers nothing.
#[test]
fn the_option_lowers_a_list_of_each_standard() {
    let d = fixture("lowering");
    let din = "text:quellen.md?references=din1505";
    assert_eq!(
        ok(&d, &["//bib | %(::onym; ::author; ::title; ::year)", din]),
        r#"%(onym = "1"; author = "Goethe, Johann Wolfgang von"; title = "Faust"; year = "1808") %(onym = "2"; author = "Alighieri, Dante"; title = "La divina commedia"; year = "1791")"#
    );
    assert_eq!(ok(&d, &["//bib:::genus", din]), "book book");
    assert_eq!(
        ok(&d, &["//cit | %(::target; ::locator)", din]),
        r#"%(target = "1"; locator = "S. 12") %(target = "2"; locator = null)"#
    );
    assert_eq!(
        ok(&d, &["//cit->cit::title", din]),
        "Faust La divina commedia"
    );
    // the two linters of the Readings
    assert_eq!(ok(&d, &["//bib[!<-cit] @| count", din]), "0");
    assert_eq!(ok(&d, &["//cit[!:::resolved] @| count", din]), "0");

    let iso = "text:sources.md?references=iso690";
    assert_eq!(
        ok(
            &d,
            &[
                "//bib | %(::onym; ::auctor; ::locus; ::officina; ::annus)",
                iso
            ]
        ),
        r#"%(onym = "1"; auctor = "VOLTAIRE"; locus = "Genève"; officina = "Cramer"; annus = "1759") %(onym = "2"; auctor = "ALIGHIERI, Dante"; locus = "Rome"; officina = "Fulgoni"; annus = "1791")"#
    );
    assert_eq!(
        ok(&d, &["//cit | %(::target; ::locator)", iso]),
        r#"%(target = "1"; locator = "p. 12") %(target = "2"; locator = null)"#
    );
    // the French list under the German grammar: no entry
    assert_eq!(
        ok(
            &d,
            &["//bib @| count", "text:sources.md?references=din1505"]
        ),
        "0"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// An article in a serial, read whole (lang's findings R1 to R4 of
/// 2026-12-08, each a defect against a sentence of the Readings):
/// the serial's title is everything between the article's title and
/// the numbering, the full stops inside it included; pages given as
/// several spans are kept whole; a span of years in a journal's
/// parenthesis gives its first; and a volume's designation that is
/// an element of its own is the entry's volume. Until 0.78 the first
/// entry answered the journal `Bartholomew's Hospital Journal` and
/// the pages `46–49`, the second the journal `Phys`, the third the
/// address `Vol. 1. Rome`, and the fourth a contribution to a book
/// called `St`.
#[test]
fn a_serial_its_pages_and_a_volume_are_read_whole() {
    let d = fixture("serial");
    let read = |standard: &str, entry: &str, fields: &str| {
        ok(
            &d,
            &[&format!(r#"= "{entry}" | bibref({standard}) | {fields}"#)],
        )
    };
    assert_eq!(
        read(
            "iso690",
            "JUNG, Carl Gustav. The Concept of the Collective Unconscious. \
             St. Bartholomew's Hospital Journal. 1936, vol. 44, p. 46-49, 64-66.",
            "%(:journal; :volume; :year; :pages; :genus)"
        ),
        r#"%(journal = "St. Bartholomew's Hospital Journal"; volume = "44"; year = "1936"; pages = "46–49, 64–66"; genus = "article")"#
    );
    assert_eq!(
        read(
            "iso690",
            "EINSTEIN, Albert. Zur Elektrodynamik bewegter Körper. Ann. Phys. \
             1905, vol. 17, no. 10, p. 891-921.",
            "%(:journal; :volume; :number; :pages)"
        ),
        r#"%(journal = "Ann. Phys"; volume = "17"; number = "10"; pages = "891–921")"#
    );
    assert_eq!(
        read(
            "iso690",
            "ALIGHIERI, Dante. La divina commedia. Vol. 1. Rome : Fulgoni, 1791.",
            "%(:title; :volume; :address; :publisher; :year)"
        ),
        r#"%(title = "La divina commedia"; volume = "1"; address = "Rome"; publisher = "Fulgoni"; year = "1791")"#
    );
    assert_eq!(
        read(
            "din1505",
            "Jung, Carl Gustav: The Concept of the Collective Unconscious. In: \
             St. Bartholomew's Hospital Journal 44 (1936/37), S. 46-49, 64-66",
            "%(:journal; :volume; :year; :pages; :genus)"
        ),
        r#"%(journal = "St. Bartholomew's Hospital Journal"; volume = "44"; year = "1936"; pages = "46–49, 64–66"; genus = "article")"#
    );
    // an entry with one span and one year reads as it did
    assert_eq!(
        read(
            "din1505",
            "Einstein, Albert: Zur Elektrodynamik bewegter Körper. In: \
             Annalen der Physik 17 (1905), Nr. 10, S. 891-921",
            "%(:journal; :volume; :number; :year; :pages; :genus)"
        ),
        r#"%(journal = "Annalen der Physik"; volume = "17"; number = "10"; year = "1905"; pages = "891–921"; genus = "article")"#
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A place that opens with `St.` is whole under both standards
/// (Readings: "A field is filled only where the grammar places it
/// without doubt"). Until 0.80 ISO 690 answered the address `Gallen`
/// (the review of 2026-12-17, values B10). The other abbreviated
/// places read as they did.
#[test]
fn a_place_that_opens_with_an_abbreviation_is_whole() {
    let d = fixture("place");
    let mut wrong = Vec::new();
    const PLAIN: &str = "%(:author; :title; :address; :publisher; :year)";
    for (tag, text, shape, want) in [
        (
            "iso690",
            "HOMER. Ilias. St. Gallen: Zollikofer, 1902.",
            PLAIN,
            "%(author = \"HOMER\"; title = \"Ilias\"; address = \"St. Gallen\"; publisher = \"Zollikofer\"; year = \"1902\")",
        ),
        (
            "iso690",
            "HOMER. Ilias. St. Gallen : Zollikofer, 1902.",
            PLAIN,
            "%(author = \"HOMER\"; title = \"Ilias\"; address = \"St. Gallen\"; publisher = \"Zollikofer\"; year = \"1902\")",
        ),
        (
            "din1505",
            "Homer: Ilias. St. Gallen : Zollikofer, 1902",
            PLAIN,
            "%(author = \"Homer\"; title = \"Ilias\"; address = \"St. Gallen\"; publisher = \"Zollikofer\"; year = \"1902\")",
        ),
        (
            "iso690",
            "GOETHE, Johann Wolfgang von. Faust. Frankfurt a. M.: S. Fischer, 1909.",
            PLAIN,
            "%(author = \"GOETHE, Johann Wolfgang von\"; title = \"Faust\"; address = \"Frankfurt a. M.\"; publisher = \"S. Fischer\"; year = \"1909\")",
        ),
        (
            "iso690",
            "VIRGIL. Aeneis. Freiburg i. Br.: Herder, 1893.",
            PLAIN,
            "%(author = \"VIRGIL\"; title = \"Aeneis\"; address = \"Freiburg i. Br.\"; publisher = \"Herder\"; year = \"1893\")",
        ),
        (
            "iso690",
            "HOMER. Ilias. Vol. 1. St. Gallen: Zollikofer, 1902.",
            "%(:title; :volume; :address; :publisher; :year)",
            "%(title = \"Ilias\"; volume = \"1\"; address = \"St. Gallen\"; publisher = \"Zollikofer\"; year = \"1902\")",
        ),
    ] {
        let got = ok(&d, &[&format!("= {text:?} | bibref({tag}) | {shape}")]);
        if got != want {
            wrong.push(format!("{tag}  {text}\n    got:  {got}\n    want: {want}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    let _ = std::fs::remove_dir_all(&d);
}

/// A book printed before 1500 is an entry as any other: the year's
/// place, after the publisher's comma, is not in doubt, and the
/// Readings ask for "a year" with no bound. The readers took 1500 to
/// 2099 alone, their guard against a number that is no year, so the
/// first printed Commedia and the first printed Homer were null with
/// no word of why (the review of 2026-12-17, values B9).
#[test]
fn a_year_before_1500_in_the_imprint_is_a_year() {
    let d = fixture("incunable");
    let mut wrong = Vec::new();
    const PLAIN: &str = "%(:author; :title; :address; :publisher; :year)";
    for (tag, text, want) in [
        (
            "din1505",
            "Alighieri, Dante: La Commedia. Foligno : Numeister, 1472",
            "%(author = \"Alighieri, Dante\"; title = \"La Commedia\"; address = \"Foligno\"; publisher = \"Numeister\"; year = \"1472\")",
        ),
        (
            "din1505",
            "Alighieri, Dante: La Commedia. Foligno : Numeister, 1499",
            "%(author = \"Alighieri, Dante\"; title = \"La Commedia\"; address = \"Foligno\"; publisher = \"Numeister\"; year = \"1499\")",
        ),
        (
            "iso690",
            "HOMER. Ilias. Florenz: Nerli, 1488.",
            "%(author = \"HOMER\"; title = \"Ilias\"; address = \"Florenz\"; publisher = \"Nerli\"; year = \"1488\")",
        ),
        // as before: from 1500 on
        (
            "din1505",
            "Alighieri, Dante: La Commedia. Foligno : Numeister, 1500",
            "%(author = \"Alighieri, Dante\"; title = \"La Commedia\"; address = \"Foligno\"; publisher = \"Numeister\"; year = \"1500\")",
        ),
        (
            "iso690",
            "HOMER. Ilias. Florenz: Nerli, 1588.",
            "%(author = \"HOMER\"; title = \"Ilias\"; address = \"Florenz\"; publisher = \"Nerli\"; year = \"1588\")",
        ),
    ] {
        let got = ok(&d, &[&format!("= {text:?} | bibref({tag}) | {PLAIN}")]);
        if got != want {
            wrong.push(format!("{tag}  {text}\n    got:  {got}\n    want: {want}"));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    // Four digits that close no element, or stand after no colon and
    // no comma, are no year still: the text meets no standard.
    for (tag, text) in [
        ("din1505", "Alighieri, Dante: La Commedia, 1472 Blatt"),
        ("iso690", "HOMER. Ilias. 1488 lines of the first book."),
    ] {
        assert_eq!(
            ok(&d, &[&format!("= {text:?} | bibref({tag})")]),
            "null",
            "{tag}  {text}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}
