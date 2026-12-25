//! The grid that `pretty` draws takes a locale (the user's ruling of
//! 2026-12-23, L117: "(d)"; spec: Output Commands, "Under a locale,
//! the grid's own by pretty(--locale=tag) or the run's, a number of
//! the grid is written in the locale's form. Under the grid's own
//! locale a text that writes a number in that form stands as a number
//! does, to the right and on the decimal mark, so that an amount that
//! nfmt wrote lines up. The grid reads a text there, and a command
//! that reads text takes its locale from its operand alone: under the
//! run's locale with no option of the grid's, and with no locale, no
//! text is taken for a number. The digits are grouped where grouping
//! is asked beside the locale, pretty(--locale=tag --grouping), as a
//! run asks for it.").
//!
//! Before it `pretty` had no option but `--precision`: a grid took a
//! locale from the run alone, and a text was a text in every grid, so
//! an amount that `nfmt` wrote stood to the left beside numbers that
//! stood to the right. Under the run's locale it still does: the
//! locale of the machine a query runs on moves no column of a CSV
//! file's digits, and the grid that reads a text is the one whose
//! command names the locale to read it by.

use std::path::{Path, PathBuf};

/// The shelf, and a ledger whose `amount` holds numbers and texts,
/// whose `paid` holds texts that write a number in the German form,
/// whose `priced` has a unit beside the digits and whose `shelfmark`
/// is an identifier of digits.
fn dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-grid-locale-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("shelf.csv"),
        "title,author,pages,price\n\
         Iliad,Homer,704,12.5\n\
         Anna Karenina,Tolstoy,474,7\n\
         Histories,Herodotus,716,22.75\n\
         Odyssey,Homer,,9.125\n\
         Aeneid,Virgil,12345,1234.5\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("ledger.json"),
        r#"[
  {"title": "Iliad", "amount": 12.5, "paid": "12,50", "priced": "12,50 EUR", "shelfmark": "007"},
  {"title": "Anna Karenina", "amount": "1.234,50", "paid": "1.234,50", "priced": "1.234,50 EUR", "shelfmark": "012"},
  {"title": "Histories", "amount": 71600, "paid": "71600", "priced": "71600 EUR", "shelfmark": "105"},
  {"title": "Odyssey", "amount": null, "paid": "-9,125", "priced": "", "shelfmark": "020"}
]
"#,
    )
    .unwrap();
    dir
}

fn run(dir: &Path, args: &[&str]) -> (bool, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("QUARB_OFFLINE", "localhost")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    )
}

/// What a run prints, byte for byte; it answers and says nothing
/// beside the answer.
fn printed(dir: &Path, args: &[&str]) -> String {
    let (ok, out, err) = run(dir, args);
    assert!(ok, "{args:?}: {err}");
    assert_eq!(err, "", "{args:?}");
    out
}

/// What a refused run says; it prints no answer.
fn refused(dir: &Path, args: &[&str]) -> String {
    let (ok, out, err) = run(dir, args);
    assert!(!ok && out.is_empty(), "{args:?}: {out}");
    err
}

const SHELF: &str = "shelf.csv";
const LEDGER: &str = "ledger.json";

/// Amounts as `nfmt` writes them under the German marks: texts.
const AMOUNTS: &str = "/row | %(::title; amount = (::price | number | nfmt(de; --decimals=2)))";
/// A column of numbers beside a column of such amounts.
const PAGES: &str = "/row | %(::title; pages = (::pages | number); \
                     amount = (::price | number | nfmt('hr-HR'; --decimals=2)))";
/// Two columns of numbers.
const NUMBERS: &str = "/row | %(::title; pages = (::pages | number); price = (::price | number))";
const ENTRIES: &str = "/* | %(::title; ::amount; ::paid; ::priced; ::shelfmark)";

/// Under the run's locale with no option of the grid's a number is
/// written in the locale's form and no text is taken for a number: a
/// column of the amounts `nfmt` wrote, of identifiers, of a CSV
/// file's digits stays to the left, by the closing command and by
/// the flag alike, whether or not the run groups. So a plain
/// `--pretty` over a CSV file draws alike under every locale, the
/// system's included.
#[test]
fn under_the_runs_locale_alone_no_text_is_taken_for_a_number() {
    let d = dir("run");
    let amounts = printed(
        &d,
        &["--locale", "de-DE", &format!("{AMOUNTS} @| pretty"), SHELF],
    );
    assert_eq!(
        amounts,
        "title          amount\n\
         -------------  --------\n\
         Iliad          12,50\n\
         Anna Karenina  7,00\n\
         Histories      22,75\n\
         Odyssey        9,13\n\
         Aeneid         1.234,50\n"
    );
    for drawn in [
        &["--locale", "de-DE", "--pretty", AMOUNTS, SHELF][..],
        &[
            "--locale",
            "de-DE",
            "--grouping",
            "--pretty",
            AMOUNTS,
            SHELF,
        ][..],
        &[
            "--locale",
            "de-DE",
            "--grouping",
            &format!("{AMOUNTS} @| pretty"),
            SHELF,
        ][..],
        // as with no locale: the grid holds no number
        &[&format!("{AMOUNTS} @| pretty"), SHELF][..],
    ] {
        assert_eq!(printed(&d, drawn), amounts, "{drawn:?}");
    }
    // numbers and texts in one column: the numbers in the locale's
    // form, the column a text column
    let entries = printed(
        &d,
        &["--locale", "de-DE", &format!("{ENTRIES} @| pretty"), LEDGER],
    );
    assert_eq!(
        entries,
        "title          amount    paid      priced        shelfmark\n\
         -------------  --------  --------  ------------  ---------\n\
         Iliad          12,5      12,50     12,50 EUR     007\n\
         Anna Karenina  1.234,50  1.234,50  1.234,50 EUR  012\n\
         Histories      71600     71600     71600 EUR     105\n\
         Odyssey                  -9,125                  020\n"
    );
    assert_eq!(
        printed(&d, &["--locale", "de-DE", "--pretty", ENTRIES, LEDGER]),
        entries
    );
    let grouped = printed(
        &d,
        &[
            "--locale",
            "de-DE",
            "--grouping",
            &format!("{ENTRIES} @| pretty"),
            LEDGER,
        ],
    );
    assert_eq!(
        grouped,
        "title          amount    paid      priced        shelfmark\n\
         -------------  --------  --------  ------------  ---------\n\
         Iliad          12,5      12,50     12,50 EUR     007\n\
         Anna Karenina  1.234,50  1.234,50  1.234,50 EUR  012\n\
         Histories      71.600    71600     71600 EUR     105\n\
         Odyssey                  -9,125                  020\n"
    );
    assert_eq!(
        printed(
            &d,
            &[
                "--locale",
                "de-DE",
                "--grouping",
                "--pretty",
                ENTRIES,
                LEDGER
            ]
        ),
        grouped
    );
    // identifiers, and a CSV file's cells: as with no locale
    let shelfmarks = printed(&d, &["/* | ::shelfmark @| pretty", LEDGER]);
    assert_eq!(
        shelfmarks,
        "value\n\
         -----\n\
         007\n\
         012\n\
         105\n\
         020\n"
    );
    for drawn in [
        &["--locale", "de-DE", "/* | ::shelfmark @| pretty", LEDGER][..],
        &["--locale", "de-DE", "--pretty", "/*::shelfmark", LEDGER][..],
        &["--locale", "en-US", "--pretty", "/*::shelfmark", LEDGER][..],
    ] {
        assert_eq!(printed(&d, drawn), shelfmarks, "{drawn:?}");
    }
    let cells = printed(&d, &["/row[..2] @| pretty(title; pages)", SHELF]);
    assert_eq!(
        cells,
        "title          pages\n\
         -------------  -----\n\
         Iliad          704\n\
         Anna Karenina  474\n"
    );
    assert_eq!(
        printed(
            &d,
            &[
                "--locale",
                "de-DE",
                "/row[..2] @| pretty(title; pages)",
                SHELF
            ]
        ),
        cells
    );
}

/// `pretty(--locale=tag)` gives the grid a locale of its own, with no
/// locale of the run: its numbers are written in the locale's form,
/// grouped where `--grouping` stands beside the tag, and the amounts
/// `nfmt` wrote line up, to the right and on the decimal mark. The
/// tag reads bare or quoted, a language alone or with its region,
/// and the options stand after the columns named.
#[test]
fn the_grid_takes_its_own_locale_by_the_commands_option() {
    let d = dir("option");
    assert_eq!(
        printed(
            &d,
            &[&format!("{AMOUNTS} @| pretty(--locale=de-DE)"), SHELF]
        ),
        "title            amount\n\
         -------------  --------\n\
         Iliad             12,50\n\
         Anna Karenina      7,00\n\
         Histories         22,75\n\
         Odyssey            9,13\n\
         Aeneid         1.234,50\n"
    );
    let own = printed(&d, &[&format!("{PAGES} @| pretty(--locale=hr-HR)"), SHELF]);
    assert_eq!(
        own,
        "title          pages    amount\n\
         -------------  -----  --------\n\
         Iliad            704     12,50\n\
         Anna Karenina    474      7,00\n\
         Histories        716     22,75\n\
         Odyssey                   9,13\n\
         Aeneid         12345  1.234,50\n"
    );
    for tag in ["\"hr-HR\"", "hr", "'hr'"] {
        assert_eq!(
            printed(&d, &[&format!("{PAGES} @| pretty(--locale={tag})"), SHELF]),
            own,
            "{tag}"
        );
    }
    // with no locale the amounts are texts
    let plain = printed(&d, &[&format!("{PAGES} @| pretty"), SHELF]);
    assert_eq!(
        plain,
        "title          pages  amount\n\
         -------------  -----  --------\n\
         Iliad            704  12,50\n\
         Anna Karenina    474  7,00\n\
         Histories        716  22,75\n\
         Odyssey               9,13\n\
         Aeneid         12345  1.234,50\n"
    );
    assert_eq!(printed(&d, &["--pretty", PAGES, SHELF]), plain);
    assert_eq!(
        printed(
            &d,
            &[
                &format!("{PAGES} @| pretty(--locale=hr-HR --grouping)"),
                SHELF
            ]
        ),
        "title           pages    amount\n\
         -------------  ------  --------\n\
         Iliad             704     12,50\n\
         Anna Karenina     474      7,00\n\
         Histories         716     22,75\n\
         Odyssey                    9,13\n\
         Aeneid         12.345  1.234,50\n"
    );
    // numbers, in the locale's form
    assert_eq!(
        printed(
            &d,
            &[&format!("{NUMBERS} @| pretty(--locale=hr-HR)"), SHELF]
        ),
        "title          pages     price\n\
         -------------  -----  --------\n\
         Iliad            704    12,5\n\
         Anna Karenina    474     7\n\
         Histories        716    22,75\n\
         Odyssey                  9,125\n\
         Aeneid         12345  1234,5\n"
    );
    assert_eq!(
        printed(
            &d,
            &[
                &format!("{NUMBERS} @| pretty(--locale=hr-HR --grouping)"),
                SHELF
            ]
        ),
        "title           pages      price\n\
         -------------  ------  ---------\n\
         Iliad             704     12,5\n\
         Anna Karenina     474      7\n\
         Histories         716     22,75\n\
         Odyssey                    9,125\n\
         Aeneid         12.345  1.234,5\n"
    );
    // after the columns named, and beside the digits
    assert_eq!(
        printed(
            &d,
            &[
                &format!("{PAGES} @| pretty(title; amount; --locale=hr-HR --grouping)"),
                SHELF
            ]
        ),
        "title            amount\n\
         -------------  --------\n\
         Iliad             12,50\n\
         Anna Karenina      7,00\n\
         Histories         22,75\n\
         Odyssey            9,13\n\
         Aeneid         1.234,50\n"
    );
    let thirds = "/row[..2] | %(::title; day = 2026-03-07; third = (::price | number) div 3)";
    assert_eq!(
        printed(
            &d,
            &[&format!("{thirds} @| pretty(-p=1 --locale=de-DE)"), SHELF]
        ),
        "title          day         third\n\
         -------------  ----------  -----\n\
         Iliad          07.03.2026    4,2\n\
         Anna Karenina  07.03.2026    2,3\n"
    );
    // a grid of numbers and instants under its own locale is the
    // grid under the run's
    assert_eq!(
        printed(&d, &[&format!("{thirds} @| pretty(--locale=de-DE)"), SHELF]),
        printed(
            &d,
            &["--locale", "de-DE", &format!("{thirds} @| pretty"), SHELF]
        )
    );
}

/// Under the grid's own locale a column whose present cells are
/// numbers and texts that write a number in the locale's form is a
/// numeric column; a text with a unit beside the digits is a text,
/// and its column stays to the left; identifiers of digits write
/// numbers, and so do a CSV file's cells. The grid's own locale
/// stands before the run's, and the canonical form named, `C` or
/// `POSIX`, is no locale.
#[test]
fn under_its_own_locale_a_column_of_numbers_and_such_texts_is_numeric() {
    let d = dir("mixed");
    let german = printed(
        &d,
        &[&format!("{ENTRIES} @| pretty(--locale=de-DE)"), LEDGER],
    );
    assert_eq!(
        german,
        "title            amount       paid  priced        shelfmark\n\
         -------------  --------  ---------  ------------  ---------\n\
         Iliad             12,5      12,50   12,50 EUR           007\n\
         Anna Karenina  1.234,50  1.234,50   1.234,50 EUR        012\n\
         Histories      71600     71600      71600 EUR           105\n\
         Odyssey                     -9,125                      020\n"
    );
    for run in ["en-US", "de-DE", "ru-RU"] {
        // the grid's own locale, under any of the run
        assert_eq!(
            printed(
                &d,
                &[
                    "--locale",
                    run,
                    &format!("{ENTRIES} @| pretty(--locale=de-DE)"),
                    LEDGER
                ]
            ),
            german,
            "{run}"
        );
    }
    // grouped: the numbers are, the texts print as written
    assert_eq!(
        printed(
            &d,
            &[
                &format!("{ENTRIES} @| pretty(--locale=de-DE --grouping)"),
                LEDGER,
            ],
        ),
        "title             amount       paid  priced        shelfmark\n\
         -------------  ---------  ---------  ------------  ---------\n\
         Iliad              12,5      12,50   12,50 EUR           007\n\
         Anna Karenina   1.234,50  1.234,50   1.234,50 EUR        012\n\
         Histories      71.600     71600      71600 EUR           105\n\
         Odyssey                      -9,125                      020\n"
    );
    // no locale: every text is a text, and a column that holds one
    // stands to the left
    let plain = printed(&d, &[&format!("{ENTRIES} @| pretty"), LEDGER]);
    assert_eq!(
        plain,
        "title          amount    paid      priced        shelfmark\n\
         -------------  --------  --------  ------------  ---------\n\
         Iliad          12.5      12,50     12,50 EUR     007\n\
         Anna Karenina  1.234,50  1.234,50  1.234,50 EUR  012\n\
         Histories      71600     71600     71600 EUR     105\n\
         Odyssey                  -9,125                  020\n"
    );
    for drawn in [
        &["--pretty", ENTRIES, LEDGER][..],
        &[
            "--locale",
            "de-DE",
            &format!("{ENTRIES} @| pretty(--locale=C)"),
            LEDGER,
        ][..],
        &[
            "--locale",
            "de-DE",
            &format!("{ENTRIES} @| pretty(--locale=POSIX)"),
            LEDGER,
        ][..],
    ] {
        assert_eq!(printed(&d, drawn), plain, "{drawn:?}");
    }
    // under the English marks the German amounts write no number,
    // and the shelfmarks' digits do
    assert_eq!(
        printed(
            &d,
            &[&format!("{ENTRIES} @| pretty(--locale=en-US)"), LEDGER]
        ),
        "title          amount    paid      priced        shelfmark\n\
         -------------  --------  --------  ------------  ---------\n\
         Iliad          12.5      12,50     12,50 EUR           007\n\
         Anna Karenina  1.234,50  1.234,50  1.234,50 EUR        012\n\
         Histories      71600     71600     71600 EUR           105\n\
         Odyssey                  -9,125                        020\n"
    );
    assert_eq!(
        printed(&d, &["/* | ::shelfmark @| pretty(--locale=de-DE)", LEDGER]),
        "value\n\
         -----\n\
         \x20 007\n\
         \x20 012\n\
         \x20 105\n\
         \x20 020\n"
    );
    assert_eq!(
        printed(
            &d,
            &["/row[..2] @| pretty(title; pages; --locale=de-DE)", SHELF]
        ),
        "title          pages\n\
         -------------  -----\n\
         Iliad            704\n\
         Anna Karenina    474\n"
    );
}

/// The flag and the closing command draw one grid under the run's
/// locale, byte for byte, under every locale's marks: the point and
/// the comma, the apostrophe, the no-break space and the narrow one,
/// and the Spanish minimum of grouping digits. A grid of numbers
/// under its own locale is that grid too; one that holds the amounts
/// `nfmt` wrote lines them up under its own.
#[test]
fn the_flag_and_the_command_draw_alike_under_every_locale() {
    let d = dir("alike");
    for (tag, numbers) in [
        ("de-DE", "de"),
        ("hr-HR", "'hr-HR'"),
        ("en-US", "en"),
        ("ru-RU", "ru"),
        ("fr-FR", "fr"),
        ("es-ES", "es"),
        ("de-CH", "'de-CH'"),
    ] {
        let amounts = format!(
            "/row | %(::title; pages = (::pages | number); \
             amount = (::price | number | nfmt({numbers}; --decimals=2)))"
        );
        for (source, query) in [
            (SHELF, amounts.as_str()),
            (SHELF, NUMBERS),
            (LEDGER, ENTRIES),
        ] {
            for grouping in [false, true] {
                let closing = format!("{query} @| pretty");
                let mut flag = vec!["--locale", tag];
                let mut command = vec!["--locale", tag];
                if grouping {
                    flag.push("--grouping");
                    command.push("--grouping");
                }
                flag.extend(["--pretty", query, source]);
                command.extend([closing.as_str(), source]);
                let drawn = printed(&d, &flag);
                assert_eq!(printed(&d, &command), drawn, "{tag} {grouping} {query}");
                if query == NUMBERS {
                    let own = format!(
                        "{query} @| pretty(--locale={tag}{})",
                        if grouping { " --grouping" } else { "" }
                    );
                    assert_eq!(
                        printed(&d, &[own.as_str(), source]),
                        drawn,
                        "{tag} {grouping}"
                    );
                }
            }
        }
    }
    // the Russian marks, grouped: the no-break space in the numbers
    // and in the amounts
    let russian = "/row | %(::title; pages = (::pages | number); \
                   amount = (::price | number | nfmt(ru; --decimals=2)))";
    assert_eq!(
        printed(
            &d,
            &[
                &format!("{russian} @| pretty(--locale=ru-RU --grouping)"),
                SHELF
            ]
        ),
        "title           pages    amount\n\
         -------------  ------  --------\n\
         Iliad             704     12,50\n\
         Anna Karenina     474      7,00\n\
         Histories         716     22,75\n\
         Odyssey                    9,13\n\
         Aeneid         12\u{a0}345  1\u{a0}234,50\n"
    );
    // Spanish groups from five digits: 1234,50 is whole, and lines up
    let spanish = "/row | %(::title; pages = (::pages | number); \
                   amount = (::price | number | nfmt(es; --decimals=2)))";
    assert_eq!(
        printed(
            &d,
            &[
                &format!("{spanish} @| pretty(--locale=es-ES --grouping)"),
                SHELF
            ]
        ),
        "title           pages   amount\n\
         -------------  ------  -------\n\
         Iliad             704    12,50\n\
         Anna Karenina     474     7,00\n\
         Histories         716    22,75\n\
         Odyssey                   9,13\n\
         Aeneid         12.345  1234,50\n"
    );
}

/// The engine's own drawing takes the option as the tool's does: a
/// table after the plain pipe, a list of records, and the command
/// inside a query, where the run's locale never reaches (a value
/// does not depend on where the query ran, and depends on what the
/// query writes).
#[test]
fn the_engines_own_drawing_takes_the_option() {
    let d = dir("engine");
    let closing = printed(
        &d,
        &[
            &format!("{PAGES} @| pretty(--locale=hr-HR --grouping)"),
            SHELF,
        ],
    );
    for query in [
        format!("{PAGES} @| # | pretty(--locale=hr-HR --grouping)"),
        format!("{PAGES} @| # @| pretty(--locale=hr-HR --grouping)"),
        format!("{PAGES} @| pretty(--locale=hr-HR --grouping) | lines"),
    ] {
        assert_eq!(printed(&d, &[&query, SHELF]), closing, "{query}");
    }
    // inside a query the run's locale draws nothing: the grid is
    // canonical, and no text is taken for a number
    assert_eq!(
        printed(
            &d,
            &[
                "--locale",
                "de-DE",
                &format!("{ENTRIES} @| pretty | lines"),
                LEDGER
            ]
        ),
        printed(&d, &[&format!("{ENTRIES} @| pretty"), LEDGER])
    );
    // and the option's does
    assert_eq!(
        printed(
            &d,
            &[
                "--locale",
                "en-US",
                &format!("{ENTRIES} @| pretty(--locale=de-DE --grouping) | lines"),
                LEDGER
            ]
        ),
        printed(
            &d,
            &[
                &format!("{ENTRIES} @| pretty(--locale=de-DE --grouping)"),
                LEDGER
            ]
        )
    );
    // a list of records of one shape is the grid, its values as the
    // list holds them (the user's ruling of 2026-12-24 on L135,
    // "(a)"): the whole number stays whole, where the table reading
    // typed its column and drew `2,0`
    assert_eq!(
        printed(
            &d,
            &["= @(%(a = 1234.5; b = '1.234,50'); %(a = 2; b = '7,00')) \
               | pretty(--locale=de-DE --grouping)"]
        ),
        "      a         b\n\
         -------  --------\n\
         1.234,5  1.234,50\n\
         \x20   2        7,00\n"
    );
    assert_eq!(
        printed(
            &d,
            &["= @(%(a = 1234.5; b = '1.234,50'); %(a = 2; b = '7,00')) | pretty"]
        ),
        "     a  b\n\
         ------  --------\n\
         1234.5  1.234,50\n\
         \x20  2    7,00\n"
    );
}

/// A tag no table covers is refused where the command runs, whoever
/// draws the grid, in the words `clean(--locale=tag)` and
/// `#(--locale=tag)` refuse one with; and so is a tag that is not
/// written in the query.
#[test]
fn an_unknown_tag_is_refused() {
    let d = dir("unknown");
    let unknown = "error REFUSED (query): refused: pretty(--locale=sv-SE): no number format for that locale (shipped: en, zh, es, ar, pt, ru, ja, de, fr, tr, it, hr)";
    for drawn in [
        &[&format!("{ENTRIES} @| pretty(--locale=sv-SE)"), LEDGER][..],
        &[
            "--locale",
            "de-DE",
            &format!("{ENTRIES} @| pretty(--locale=sv-SE)"),
            LEDGER,
        ][..],
        &[
            "--pretty",
            &format!("{ENTRIES} @| pretty(--locale=sv-SE)"),
            LEDGER,
        ][..],
        &[
            &format!("{ENTRIES} @| pretty(--locale=sv-SE --grouping) | lines"),
            LEDGER,
        ][..],
        &[&format!("{PAGES} @| # | pretty(--locale=sv-SE)"), SHELF][..],
    ] {
        assert_eq!(refused(&d, drawn), unknown, "{drawn:?}");
    }
    assert_eq!(
        refused(
            &d,
            &[&format!("{PAGES} @| pretty(--locale=::title)"), SHELF]
        ),
        "error REFUSED (query): refused: pretty(--locale=…): the locale is a tag written in the query, 'pretty(--locale=de-DE)'"
    );
}

/// `--grouping` with no `--locale=` beside it is refused, wherever
/// the command runs and whatever the run prints under (the user's
/// ruling of 2026-12-23): the option has one meaning, grouping asked
/// beside the grid's own locale, and one that does nothing says so.
/// A run groups by its own switch, which does not group a grid that
/// names its own locale.
#[test]
fn grouping_with_no_locale_beside_it_is_refused() {
    let d = dir("grouping");
    let alone = "error REFUSED (query): refused: pretty(--grouping): grouping is asked beside the command's own locale, 'pretty(--locale=tag --grouping)'";
    for drawn in [
        &[&format!("{NUMBERS} @| pretty(--grouping)"), SHELF][..],
        &[
            "--locale",
            "de-DE",
            &format!("{NUMBERS} @| pretty(--grouping)"),
            SHELF,
        ][..],
        &[
            "--locale",
            "de-DE",
            "--grouping",
            &format!("{NUMBERS} @| pretty(--grouping)"),
            SHELF,
        ][..],
        &[
            "--pretty",
            &format!("{NUMBERS} @| pretty(--grouping)"),
            SHELF,
        ][..],
        &[&format!("{NUMBERS} @| pretty(-p=1 --grouping)"), SHELF][..],
        &[&format!("{NUMBERS} @| pretty(--grouping) | lines"), SHELF][..],
        &[&format!("{PAGES} @| # | pretty(--grouping)"), SHELF][..],
        &["= 1234.5 | pretty(--grouping)"][..],
    ] {
        assert_eq!(refused(&d, drawn), alone, "{drawn:?}");
    }
    assert_eq!(
        printed(
            &d,
            &[
                "--locale",
                "de-DE",
                "--grouping",
                &format!("{NUMBERS} @| pretty(--locale=hr-HR)"),
                SHELF
            ]
        ),
        printed(
            &d,
            &[&format!("{NUMBERS} @| pretty(--locale=hr-HR)"), SHELF]
        )
    );
}

/// The two options are `-l` and `-g` in short, and the short forms
/// bundle as any do, the one that takes a value last (the user's
/// words of 2026-12-23: "Make sure --grouping and --locale have short
/// opts -g and -l", "so pretty(--grouping --locale=hr) could be
/// compressed to pretty(-gl=hr)"; spec: Output Commands,
/// "pretty(-gl=hr-HR) is pretty(--grouping --locale=hr-HR)"). Before
/// them the two were long alone, and `pretty(-l=hr-HR)` was refused
/// at the parse. `-g` with no locale of the grid's beside it is
/// refused as `--grouping` is, and the refusal names `--locale=tag`.
/// Nothing moves elsewhere: in the keyed commands `-l` is
/// `--lower-first`, a switch, and `--locale` is long.
#[test]
fn the_two_options_have_short_forms_that_bundle() {
    let d = dir("short");
    let one = "= %(n = 1234567.5)";
    let grouped = printed(&d, &[&format!("{one} @| pretty(-gl=hr-HR)")]);
    assert_eq!(
        grouped,
        "          n\n\
         -----------\n\
         1.234.567,5\n"
    );
    for long in [
        "pretty(--grouping --locale=hr-HR)",
        "pretty(-g -l=hr-HR)",
        "pretty(-l=hr-HR -g)",
        "pretty(-g --locale=hr-HR)",
        "pretty(-l=hr-HR --grouping)",
        "pretty(-gl=\"hr-HR\")",
    ] {
        assert_eq!(
            printed(&d, &[&format!("{one} @| {long}")]),
            grouped,
            "{long}"
        );
    }
    assert_eq!(
        printed(&d, &[&format!("{one} @| pretty(-l=hr-HR)")]),
        "        n\n\
         ---------\n\
         1234567,5\n"
    );
    assert_eq!(
        printed(&d, &[&format!("{one} @| pretty(-l=hr-HR)")]),
        printed(&d, &[&format!("{one} @| pretty(--locale=hr-HR)")])
    );
    // beside the digits
    assert_eq!(
        printed(&d, &[&format!("{one} @| pretty(-gl=hr-HR -p=0)")]),
        "        n\n\
         ---------\n\
         1.234.568\n"
    );
    // the engine's own drawing and the tool's, and the columns named
    let closing = printed(&d, &[&format!("{PAGES} @| pretty(-gl=hr-HR)"), SHELF]);
    assert_eq!(
        closing,
        printed(
            &d,
            &[
                &format!("{PAGES} @| pretty(--locale=hr-HR --grouping)"),
                SHELF
            ]
        )
    );
    for query in [
        format!("{PAGES} @| # | pretty(-gl=hr-HR)"),
        format!("{PAGES} @| pretty(-gl=hr-HR) | lines"),
    ] {
        assert_eq!(printed(&d, &[&query, SHELF]), closing, "{query}");
    }
    assert_eq!(
        printed(
            &d,
            &[
                &format!("{PAGES} @| pretty(title; amount; -gl=hr-HR)"),
                SHELF
            ]
        ),
        "title            amount\n\
         -------------  --------\n\
         Iliad             12,50\n\
         Anna Karenina      7,00\n\
         Histories         22,75\n\
         Odyssey            9,13\n\
         Aeneid         1.234,50\n"
    );
    // `-g` with no locale beside it, alone or in a bundle
    let alone = "error REFUSED (query): refused: pretty(--grouping): grouping is asked beside the command's own locale, 'pretty(--locale=tag --grouping)'";
    for query in [
        format!("{one} @| pretty(-g)"),
        format!("{one} @| pretty(-gp=1)"),
        format!("{NUMBERS} @| pretty(-g) | lines"),
    ] {
        let mut args = vec![query.as_str()];
        if query.starts_with('/') {
            args.push(SHELF);
        }
        assert_eq!(refused(&d, &args), alone, "{query}");
    }
    // a tag no table covers, in the bundle
    assert_eq!(
        refused(&d, &[&format!("{one} @| pretty(-gl='sv-SE')")]),
        "error REFUSED (query): refused: pretty(--locale=sv-SE): no number format for that locale (shipped: en, zh, es, ar, pt, ru, ja, de, fr, tr, it, hr)"
    );
    // the option that takes a value stands last in its bundle
    assert_eq!(
        refused(&d, &[&format!("{one} @| pretty(-lg=hr-HR)")]),
        "error SYNTAX (query): parse error: '-l' in '-lg' takes a value and stands last in a bundle: '-l=tag' after the switches (at character 33)"
    );
    // elsewhere `-l` is the switch it was, and `--locale` long
    assert_eq!(
        refused(&d, &["/row @| sort_by(::title; -l=hr-HR) | ::title", SHELF]),
        "error SYNTAX (query): parse error: option '-l' of 'sort_by' is a switch and takes no value; the signature: sort_by{stream}(key; key…; -d|--desc -i|--ignore-case -l|--lower-first -u|--upper-first --locale=tag? --as=kind?) (at character 36)"
    );
    assert_eq!(
        printed(&d, &["/row @| sort_by(::title; -l) | ::title", SHELF]),
        printed(
            &d,
            &["/row @| sort_by(::title; --lower-first) | ::title", SHELF]
        )
    );
    assert_eq!(
        refused(&d, &["= '1.234,5' | clean(-l=hr-HR)"]),
        "error SYNTAX (query): parse error: 'clean' has no option '-l'; the signature: clean{table}(col…; --null=list? --locale=tag? --sci --autounits --autounit=col… --slugs[=sep] --units=record? --unit=unit?) / clean{value}(--null=list? --locale=tag? --sci) (at character 29)"
    );
    // `man pretty` names the two
    let man = printed(&d, &["man", "pretty"]);
    assert!(
        man.contains(
            "  synopsis  pretty{stream}(col…; -p|--precision=n? -l|--locale=tag? -g|--grouping)\n"
        ),
        "{man}"
    );
}

/// The run has the two letters too: `qua -l TAG` is `--locale TAG`
/// and `qua -g` is `--grouping`, bundled as the shell bundles them,
/// the one that takes a value last, `qua -gl hr-HR` (the user's words
/// of 2026-12-23, "Make sure --grouping and --locale have short opts
/// -g and -l", as the documents read them for the run: spec, Output
/// Locale, "in the reference tool, --locale or -l", "--grouping, -g
/// in short"). Before, `-g` was no option of the tool's, and `-l`
/// was the hidden short of `--lines`, which this tool refuses and
/// the calculator takes; the calculator keeps it.
#[test]
fn the_run_has_the_two_short_switches() {
    let d = dir("run-short");
    let one = "= 1234567.5";
    let grouped = printed(&d, &["-gl", "hr-HR", one]);
    assert_eq!(grouped, "1.234.567,5\n");
    for run in [
        &["--grouping", "--locale", "hr-HR"][..],
        &["-g", "-l", "hr-HR"][..],
        &["-l", "hr-HR", "-g"][..],
        &["-g", "--locale", "hr-HR"][..],
        &["-gl=hr-HR"][..],
    ] {
        let mut args = run.to_vec();
        args.push(one);
        assert_eq!(printed(&d, &args), grouped, "{run:?}");
    }
    assert_eq!(printed(&d, &["-l", "hr-HR", one]), "1234567,5\n");
    assert_eq!(
        printed(&d, &["-l", "hr-HR", one]),
        printed(&d, &["--locale", "hr-HR", one])
    );
    // with no locale the switch groups nothing, as the long one
    assert_eq!(printed(&d, &["-g", one]), printed(&d, &["--grouping", one]));
    assert_eq!(printed(&d, &["-g", one]), printed(&d, &[one]));
    // the flag's grid, and a grid's own locale before the run's
    assert_eq!(
        printed(&d, &["-gl", "hr-HR", "--pretty", NUMBERS, SHELF]),
        printed(
            &d,
            &[
                "--grouping",
                "--locale",
                "hr-HR",
                "--pretty",
                NUMBERS,
                SHELF
            ]
        )
    );
    assert_eq!(
        printed(
            &d,
            &[
                "-gl",
                "hr-HR",
                &format!("{NUMBERS} @| pretty(-l=de-CH)"),
                SHELF
            ]
        ),
        printed(
            &d,
            &[&format!("{NUMBERS} @| pretty(--locale=de-CH)"), SHELF]
        )
    );
    // `--lines` is the calculator's still
    assert_eq!(
        refused(&d, &["--lines", "= 1"]),
        "Error: --lines is the calculator's: pipe the text to qc"
    );
}
