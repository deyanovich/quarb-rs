//! A host that draws a closing `@| pretty` itself reads the command's
//! options as the tool does (the backlog's WI139). The session's
//! host, the Python host and the playground take the command off
//! before the run, read the nodes into rows and draw the two grids,
//! the text and the HTML. They drew the plain grid and read no
//! option: `@| pretty(-p=1)` drew every digit, `@| pretty(--locale=…)`
//! drew with no locale, and a tag no table covers was not refused,
//! the command never running. One function of the engine's draws the
//! two grids for the three of them, `ClosingTable::drawn`, and the
//! run refuses for the command what it refuses where it runs.
//!
//! Each text grid held here is the grid `qua` prints for the same
//! query over the same shelf, byte for byte before its last newline:
//! the tool's side of them is `qua/tests/grid_locale.rs` and
//! `qua/tests/pretty_flag.rs`. The refusals are the tool's lines.
use quarb_session::doc::Doc;
use quarb_session::{LocalExecutor, MemStore, Session};

const SHELF: &str = "title,author,pages,price\n\
                     Iliad,Homer,704,12.5\n\
                     Anna Karenina,Tolstoy,474,7\n\
                     Histories,Herodotus,716,22.75\n\
                     Odyssey,Homer,,9.125\n\
                     Aeneid,Virgil,12345,1234.5\n";

/// A ledger whose `amount` holds numbers and texts, whose `paid`
/// holds texts that write a number in the German form, whose
/// `priced` has a unit beside the digits and whose `shelfmark` is an
/// identifier of digits.
const LEDGER: &str = r#"[
  {"title": "Iliad", "amount": 12.5, "paid": "12,50", "priced": "12,50 EUR", "shelfmark": "007"},
  {"title": "Anna Karenina", "amount": "1.234,50", "paid": "1.234,50", "priced": "1.234,50 EUR", "shelfmark": "012"},
  {"title": "Histories", "amount": 71600, "paid": "71600", "priced": "71600 EUR", "shelfmark": "105"},
  {"title": "Odyssey", "amount": null, "paid": "-9,125", "priced": "", "shelfmark": "020"}
]
"#;

fn session(text: &str, format: &str) -> Session {
    Session::new(
        Box::new(LocalExecutor::new(
            Doc::parse(text, format).unwrap(),
            (1_753_500_000, 0),
            false,
        )),
        Box::new(MemStore),
    )
}

/// The two grids of a line that closes in `@| pretty`: the text, the
/// one cell of the answer, and the HTML's lines.
fn grids(s: &Session, query: &str) -> (String, Vec<String>) {
    let (cells, html) = s
        .eval_table(query)
        .unwrap_or_else(|e| panic!("{query}: {e:#}"));
    assert_eq!(cells.len(), 1, "{query}");
    let html = html.unwrap_or_else(|| panic!("{query}: no grid"));
    (
        cells[0].display(),
        html.lines().map(str::to_string).collect(),
    )
}

fn text(s: &Session, query: &str) -> String {
    grids(s, query).0
}

/// The line a refused query is told by, as the session's host tells
/// it.
fn refused(s: &Session, query: &str) -> String {
    let e = match s.eval_table(query) {
        Ok((cells, _)) => panic!(
            "{query}: answered {:?}",
            cells.iter().map(|c| c.display()).collect::<Vec<_>>()
        ),
        Err(e) => e,
    };
    quarb::diagnostic::told(e.as_ref()).unwrap_or_else(|| panic!("{query}: {e:#}"))
}

/// A column of numbers beside a column of the amounts `nfmt` wrote.
const PAGES: &str = "/row | %(::title; pages = (::pages | number); \
                     amount = (::price | number | nfmt('hr-HR'; --decimals=2)))";
/// Two columns of numbers.
const NUMBERS: &str = "/row | %(::title; pages = (::pages | number); price = (::price | number))";
const THIRDS: &str = "/row[..2] | %(::title; third = (::price | number) div 3)";
const ENTRIES: &str = "/* | %(::title; ::amount; ::paid; ::priced; ::shelfmark)";

/// The digits: `-p=n` where the command writes them, else the
/// session's (`session(--precision=n)`), else six; in the text grid
/// and in the HTML grid alike. With no option the text grid is the
/// grid `pretty` draws everywhere, its numeric columns to the right.
#[test]
fn a_closing_table_is_drawn_with_the_commands_digits() {
    let s = session(SHELF, "csv");
    let (six, html) = grids(&s, &format!("{THIRDS} @| pretty"));
    assert_eq!(
        six,
        "title             third\n\
         -------------  --------\n\
         Iliad          4.166667\n\
         Anna Karenina  2.333333"
    );
    assert_eq!(
        html,
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th>title</th><th class="num">third</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td>Iliad</td><td class="num">4.166667</td></tr>"#,
            r#"<tr><td>Anna Karenina</td><td class="num">2.333333</td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
    let (one, html) = grids(&s, &format!("{THIRDS} @| pretty(-p=1)"));
    assert_eq!(
        one,
        "title          third\n\
         -------------  -----\n\
         Iliad            4.2\n\
         Anna Karenina    2.3"
    );
    assert_eq!(
        html,
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th>title</th><th class="num">third</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td>Iliad</td><td class="num">4.2</td></tr>"#,
            r#"<tr><td>Anna Karenina</td><td class="num">2.3</td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
    assert_eq!(
        text(&s, &format!("{THIRDS} @| pretty(--precision=0)")),
        "title          third\n\
         -------------  -----\n\
         Iliad              4\n\
         Anna Karenina      2"
    );
    // numbers to the right and on the point, a text to the left
    assert_eq!(
        text(&s, &format!("{NUMBERS} @| pretty")),
        "title          pages     price\n\
         -------------  -----  --------\n\
         Iliad            704    12.5\n\
         Anna Karenina    474     7\n\
         Histories        716    22.75\n\
         Odyssey                  9.125\n\
         Aeneid         12345  1234.5"
    );
    // the session's digits where the command writes none
    s.eval("session(--precision=1)").unwrap();
    assert_eq!(grids(&s, &format!("{THIRDS} @| pretty")), (one, html));
    assert_eq!(
        text(&s, &format!("{THIRDS} @| pretty(-p=3)")),
        "title          third\n\
         -------------  -----\n\
         Iliad          4.167\n\
         Anna Karenina  2.333"
    );
}

/// The grid's own locale, `--locale=tag`, and `--grouping` beside
/// it: a number in the locale's form, and a text that writes a
/// number in that form set as a number is, in both grids. With no
/// option no text is taken for a number. The options stand after
/// the columns named, and beside the digits.
#[test]
fn a_closing_table_takes_its_own_locale_and_its_grouping() {
    let s = session(SHELF, "csv");
    assert_eq!(
        text(&s, &format!("{PAGES} @| pretty")),
        "title          pages  amount\n\
         -------------  -----  --------\n\
         Iliad            704  12,50\n\
         Anna Karenina    474  7,00\n\
         Histories        716  22,75\n\
         Odyssey               9,13\n\
         Aeneid         12345  1.234,50"
    );
    assert_eq!(
        text(&s, &format!("{PAGES} @| pretty(--locale=hr-HR)")),
        "title          pages    amount\n\
         -------------  -----  --------\n\
         Iliad            704     12,50\n\
         Anna Karenina    474      7,00\n\
         Histories        716     22,75\n\
         Odyssey                   9,13\n\
         Aeneid         12345  1.234,50"
    );
    assert_eq!(
        text(&s, &format!("{PAGES} @| pretty(--locale=hr-HR --grouping)")),
        "title           pages    amount\n\
         -------------  ------  --------\n\
         Iliad             704     12,50\n\
         Anna Karenina     474      7,00\n\
         Histories         716     22,75\n\
         Odyssey                    9,13\n\
         Aeneid         12.345  1.234,50"
    );
    assert_eq!(
        text(
            &s,
            &format!("{NUMBERS} @| pretty(--locale=hr-HR --grouping)")
        ),
        "title           pages      price\n\
         -------------  ------  ---------\n\
         Iliad             704     12,5\n\
         Anna Karenina     474      7\n\
         Histories         716     22,75\n\
         Odyssey                    9,125\n\
         Aeneid         12.345  1.234,5"
    );
    assert_eq!(
        text(
            &s,
            &format!("{PAGES} @| pretty(title; amount; --locale=hr-HR --grouping)")
        ),
        "title            amount\n\
         -------------  --------\n\
         Iliad             12,50\n\
         Anna Karenina      7,00\n\
         Histories         22,75\n\
         Odyssey            9,13\n\
         Aeneid         1.234,50"
    );
    assert_eq!(
        text(
            &s,
            "/row[..2] | %(::title; day = 2026-03-07; third = (::price | number) div 3) \
             @| pretty(-p=1 --locale=de-DE)"
        ),
        "title          day         third\n\
         -------------  ----------  -----\n\
         Iliad          07.03.2026    4,2\n\
         Anna Karenina  07.03.2026    2,3"
    );
    // the two options in short, bundled, as the long ones
    for short in ["-gl=hr-HR", "-g -l=hr-HR", "-l=hr-HR --grouping"] {
        assert_eq!(
            grids(&s, &format!("{PAGES} @| pretty({short})")),
            grids(&s, &format!("{PAGES} @| pretty(--locale=hr-HR --grouping)")),
            "{short}"
        );
    }
    // a CSV file's cells are texts: of digits under the grid's own
    // locale, to the left with none
    assert_eq!(
        text(&s, "/row[..2] @| pretty(title; pages; --locale=de-DE)"),
        "title          pages\n\
         -------------  -----\n\
         Iliad            704\n\
         Anna Karenina    474"
    );
    assert_eq!(
        text(&s, "/row[..2] @| pretty(title; pages)"),
        "title          pages\n\
         -------------  -----\n\
         Iliad          704\n\
         Anna Karenina  474"
    );
    // the canonical form named is no locale
    assert_eq!(
        text(&s, &format!("{NUMBERS} @| pretty(--locale=C)")),
        text(&s, &format!("{NUMBERS} @| pretty"))
    );
    // numbers and texts in one column
    let l = session(LEDGER, "json");
    let (plain, html) = grids(&l, &format!("{ENTRIES} @| pretty"));
    assert_eq!(
        plain,
        "title          amount    paid      priced        shelfmark\n\
         -------------  --------  --------  ------------  ---------\n\
         Iliad          12.5      12,50     12,50 EUR     007\n\
         Anna Karenina  1.234,50  1.234,50  1.234,50 EUR  012\n\
         Histories      71600     71600     71600 EUR     105\n\
         Odyssey                  -9,125                  020"
    );
    assert_eq!(
        html,
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th>title</th><th>amount</th><th>paid</th><th>priced</th><th>shelfmark</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td>Iliad</td><td class="num">12.5</td><td>12,50</td><td>12,50 EUR</td><td>007</td></tr>"#,
            r#"<tr><td>Anna Karenina</td><td>1.234,50</td><td>1.234,50</td><td>1.234,50 EUR</td><td>012</td></tr>"#,
            r#"<tr><td>Histories</td><td class="num">71600</td><td>71600</td><td>71600 EUR</td><td>105</td></tr>"#,
            r#"<tr><td>Odyssey</td><td class="null"></td><td>-9,125</td><td></td><td>020</td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
    assert_eq!(
        text(&l, &format!("{ENTRIES} @| pretty(--locale=de-DE)")),
        "title            amount       paid  priced        shelfmark\n\
         -------------  --------  ---------  ------------  ---------\n\
         Iliad             12,5      12,50   12,50 EUR           007\n\
         Anna Karenina  1.234,50  1.234,50   1.234,50 EUR        012\n\
         Histories      71600     71600      71600 EUR           105\n\
         Odyssey                     -9,125                      020"
    );
    let grouped = grids(
        &l,
        &format!("{ENTRIES} @| pretty(--locale=de-DE --grouping)"),
    );
    assert_eq!(
        grouped.0,
        "title             amount       paid  priced        shelfmark\n\
         -------------  ---------  ---------  ------------  ---------\n\
         Iliad              12,5      12,50   12,50 EUR           007\n\
         Anna Karenina   1.234,50  1.234,50   1.234,50 EUR        012\n\
         Histories      71.600     71600      71600 EUR           105\n\
         Odyssey                      -9,125                      020"
    );
    assert_eq!(
        grouped.1,
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th>title</th><th class="num">amount</th><th class="num">paid</th><th>priced</th><th class="num">shelfmark</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td>Iliad</td><td class="num aligned">    12,5 </td><td class="num aligned">   12,50 </td><td>12,50 EUR</td><td class="num">007</td></tr>"#,
            r#"<tr><td>Anna Karenina</td><td class="num aligned"> 1.234,50</td><td class="num aligned">1.234,50 </td><td>1.234,50 EUR</td><td class="num">012</td></tr>"#,
            r#"<tr><td>Histories</td><td class="num aligned">71.600   </td><td class="num aligned">71600    </td><td>71600 EUR</td><td class="num">105</td></tr>"#,
            r#"<tr><td>Odyssey</td><td class="null"></td><td class="num aligned">   -9,125</td><td></td><td class="num">020</td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
    assert_eq!(
        text(&l, &format!("{ENTRIES} @| pretty(--locale=en-US)")),
        "title          amount    paid      priced        shelfmark\n\
         -------------  --------  --------  ------------  ---------\n\
         Iliad          12.5      12,50     12,50 EUR           007\n\
         Anna Karenina  1.234,50  1.234,50  1.234,50 EUR        012\n\
         Histories      71600     71600     71600 EUR           105\n\
         Odyssey                  -9,125                        020"
    );
    // the road of the rich form draws the same two
    l.set_pretty(quarb::PrettyMode::Structures);
    let (cells, html) = l
        .eval_rich(&format!("{ENTRIES} @| pretty(--locale=de-DE --grouping)"))
        .unwrap();
    assert_eq!(cells[0].display(), grouped.0);
    assert_eq!(
        html.unwrap().lines().collect::<Vec<_>>(),
        grouped.1.iter().map(String::as_str).collect::<Vec<_>>()
    );
}

/// What the command refuses where it runs is refused where a host
/// takes it off, in the tool's lines and never passed over: a tag no
/// table covers, a tag that is not written in the query, and a
/// `--grouping` with no locale beside it.
#[test]
fn what_the_command_refuses_is_refused_where_it_is_taken_off() {
    let s = session(SHELF, "csv");
    assert_eq!(
        refused(&s, &format!("{PAGES} @| pretty(--locale=sv-SE)")),
        "error REFUSED (query): refused: pretty(--locale=sv-SE): no number format for that locale (shipped: en, zh, es, ar, pt, ru, ja, de, fr, tr, it, hr)"
    );
    assert_eq!(
        refused(&s, &format!("{NUMBERS} @| pretty(--grouping)")),
        "error REFUSED (query): refused: pretty(--grouping): grouping is asked beside the command's own locale, 'pretty(--locale=tag --grouping)'"
    );
    assert_eq!(
        refused(&s, &format!("{NUMBERS} @| pretty(-g)")),
        refused(&s, &format!("{NUMBERS} @| pretty(--grouping)"))
    );
    assert_eq!(
        refused(&s, &format!("{PAGES} @| pretty(--locale=::title)")),
        "error REFUSED (query): refused: pretty(--locale=…): the locale is a tag written in the query, 'pretty(--locale=de-DE)'"
    );
    // on the road of the rich form too
    s.set_pretty(quarb::PrettyMode::Structures);
    for query in [
        format!("{PAGES} @| pretty(--locale=sv-SE --grouping)"),
        format!("{NUMBERS} @| pretty(-p=1 --grouping)"),
    ] {
        let e = s
            .eval_rich(&query)
            .err()
            .unwrap_or_else(|| panic!("{query}"));
        let line = quarb::diagnostic::told(e.as_ref()).unwrap();
        assert!(
            line.starts_with("error REFUSED (query): refused: pretty(--"),
            "{line}"
        );
    }
    // and the session answers the next line
    assert_eq!(text(&s, &format!("{NUMBERS} @| pretty")).lines().count(), 7);
}
