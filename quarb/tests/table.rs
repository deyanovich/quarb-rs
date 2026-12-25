//! The HTML grid beside the text table: one record stream, one
//! column rule, the cells typed for the stylesheet.
use quarb::{TABLE_CSS, Value, closes_with_table, table_columns, table_html_plain};

fn rec(fields: &[(&str, Value)]) -> Value {
    Value::Record(
        fields
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect(),
    )
}

#[test]
fn the_grid_has_a_header_a_row_per_record_and_typed_cells() {
    let rows = vec![
        rec(&[
            ("title", Value::Str("Anna Karenina".into())),
            ("price", Value::Int(25)),
        ]),
        rec(&[
            ("title", Value::Str("Iliad & Odyssey".into())),
            ("price", Value::Null),
        ]),
    ];
    let html = table_html_plain(&rows, None);
    assert!(html.starts_with("<table class=\"quarb-table\">\n<thead>\n<tr><th>title</th><th class=\"num\">price</th></tr>"), "{html}");
    assert!(
        html.contains("<tr><td>Anna Karenina</td><td class=\"num\">25</td></tr>"),
        "{html}"
    );
    assert!(
        html.contains("<td>Iliad &amp; Odyssey</td><td class=\"null\"></td>"),
        "{html}"
    );
    assert!(html.ends_with("</tbody>\n</table>"), "{html}");
}

/// A cell that the grid of `pretty` filled is marked `aligned`, and
/// the stylesheet sets such a cell in the face of one width, where
/// the spaces count and the text does not break (the markup of the
/// columns is held in `quarb-session/tests/grid_aligned.rs`).
#[test]
fn the_stylesheet_sets_a_filled_cell_in_a_face_of_one_width() {
    for rule in [
        ".quarb-table td.nested,\n.quarb-table td.time,\n.quarb-table td.aligned {\n  \
         font-family: var(--quarb-mono, ui-monospace, SFMono-Regular, Menlo, monospace);",
        ".quarb-table td.aligned {\n  white-space: pre;\n}",
    ] {
        assert!(TABLE_CSS.contains(rule), "{rule}");
    }
    // a column of numbers of differing decimals: filled and marked
    let rows = vec![
        rec(&[("price", Value::Float(12.5))]),
        rec(&[("price", Value::Float(7.25))]),
        rec(&[("price", Value::Int(3))]),
    ];
    assert_eq!(
        table_html_plain(&rows, None)
            .lines()
            .filter(|l| l.contains("<td"))
            .collect::<Vec<_>>(),
        [
            r#"<tr><td class="num aligned">12.5 </td></tr>"#,
            r#"<tr><td class="num aligned"> 7.25</td></tr>"#,
            r#"<tr><td class="num aligned"> 3   </td></tr>"#,
        ]
    );
}

#[test]
fn named_columns_select_and_order_and_a_scalar_rides_value() {
    let rows = vec![rec(&[("a", Value::Int(1)), ("b", Value::Int(2))])];
    let cols = vec!["b".to_string(), "a".to_string(), "c".to_string()];
    assert_eq!(table_columns(&rows, Some(&cols)), cols);
    let html = table_html_plain(&rows, Some(&cols));
    assert!(
        html.contains("<th class=\"num\">b</th><th class=\"num\">a</th><th>c</th>"),
        "{html}"
    );
    assert!(
        html.contains("<td class=\"num\">2</td><td class=\"num\">1</td><td class=\"null\"></td>"),
        "{html}"
    );
    let scalars = vec![Value::Str("x".into()), Value::Int(3)];
    assert_eq!(table_columns(&scalars, None), ["value"]);
    let html = table_html_plain(&scalars, None);
    // A mixed column is not numeric: the header stays left.
    assert!(html.contains("<th>value</th>"), "{html}");
    assert!(
        html.contains("<td>x</td>") && html.contains("<td class=\"num\">3</td>"),
        "{html}"
    );
}

#[test]
fn text_is_escaped_and_nested_values_are_marked() {
    let rows = vec![rec(&[
        ("t", Value::Str("<b>\"x\" & 'y'</b>".into())),
        ("l", Value::list(vec![Value::Int(1), Value::Int(2)])),
    ])];
    let html = table_html_plain(&rows, None);
    assert!(
        html.contains("<td>&lt;b&gt;&quot;x&quot; &amp; &#39;y&#39;&lt;/b&gt;</td>"),
        "{html}"
    );
    assert!(html.contains("<td class=\"nested\">@(1; 2)</td>"), "{html}");
}

#[test]
fn the_rule_is_the_closing_command() {
    assert!(closes_with_table("/books/* | %(t = /title::) @| pretty"));
    assert!(closes_with_table("/books/* @| pretty(title; price)"));
    assert!(closes_with_table("//*<tabula> @| pretty"));
    assert!(closes_with_table(
        "//a[::href] | %(t = ::; h = ::href) @| pretty"
    ));
    assert!(!closes_with_table("/books/* @| csv"));
    assert!(!closes_with_table("/books/* @| pretty | first"));
    assert!(!closes_with_table("/books/* | table"));
    assert!(!closes_with_table("/books/*"));
    assert!(!closes_with_table("not a query ]["));
    assert!(TABLE_CSS.contains(".quarb-table"));
}

/// Under the grid's own locale, `pretty(--locale=tag)`, the HTML
/// grid's column of numbers is the text grid's (the user's ruling of
/// 2026-12-23, L117; spec: Output Commands, "Under the grid's own
/// locale a text that writes a number in that form stands as a
/// number does"): a column whose present cells are all numbers or
/// texts that write a number in the locale's form has its header
/// and those texts marked `class="num"`, the texts as written; a
/// text with a unit beside the digits is a text. Under the host's
/// locale with no option of the grid's, and with no locale, no text
/// is taken for a number, and the grid is as it was.
#[test]
fn under_a_locale_a_text_that_writes_a_number_is_set_as_one() {
    let text = |s: &str| Value::Str(s.into());
    let rows = vec![
        rec(&[
            ("title", text("Iliad")),
            ("amount", Value::Float(12.5)),
            ("paid", text("12,50")),
            ("priced", text("12,50 EUR")),
            ("shelfmark", text("007")),
        ]),
        rec(&[
            ("title", text("Anna Karenina")),
            ("amount", text("1.234,50")),
            ("paid", text("1.234,50")),
            ("priced", text("1.234,50 EUR")),
            ("shelfmark", text("012")),
        ]),
        rec(&[
            ("title", text("Histories")),
            ("amount", Value::Int(71600)),
            ("paid", text("71600")),
            ("priced", text("71600 EUR")),
            ("shelfmark", text("105")),
        ]),
        rec(&[
            ("title", text("Odyssey")),
            ("amount", Value::Null),
            ("paid", text("-9,125")),
            ("priced", text("")),
            ("shelfmark", text("020")),
        ]),
    ];
    let lines = |drawn: String| -> Vec<String> { drawn.lines().map(str::to_string).collect() };
    let de = quarb::locale::for_tag("de-DE").unwrap();
    let grouped = quarb::locale::OutputLocale {
        grouping: true,
        ..de
    };
    let en = quarb::locale::for_tag("en-US").unwrap();
    assert_eq!(
        lines(quarb::table_html_under(&rows, None, &de)),
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th>title</th><th class="num">amount</th><th class="num">paid</th><th>priced</th><th class="num">shelfmark</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td>Iliad</td><td class="num aligned">   12,5 </td><td class="num aligned">   12,50 </td><td>12,50 EUR</td><td class="num">007</td></tr>"#,
            r#"<tr><td>Anna Karenina</td><td class="num aligned">1.234,50</td><td class="num aligned">1.234,50 </td><td>1.234,50 EUR</td><td class="num">012</td></tr>"#,
            r#"<tr><td>Histories</td><td class="num aligned">71600   </td><td class="num aligned">71600    </td><td>71600 EUR</td><td class="num">105</td></tr>"#,
            r#"<tr><td>Odyssey</td><td class="null"></td><td class="num aligned">   -9,125</td><td></td><td class="num">020</td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
    // the terminal's grid of the same rows: the same three columns
    // to the right
    assert_eq!(
        lines(quarb::tabulate_pretty_under(&rows, None, &de, 6)),
        [
            "title            amount       paid  priced        shelfmark",
            "-------------  --------  ---------  ------------  ---------",
            "Iliad             12,5      12,50   12,50 EUR           007",
            "Anna Karenina  1.234,50  1.234,50   1.234,50 EUR        012",
            "Histories      71600     71600      71600 EUR           105",
            "Odyssey                     -9,125                      020",
        ]
    );
    // grouped: the numbers are, the texts print as written
    assert_eq!(
        lines(quarb::table_html_under(&rows, None, &grouped)),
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
    // under the English marks the German amounts write no number,
    // and the shelfmarks' digits do
    assert_eq!(
        lines(quarb::table_html_under(&rows, None, &en)),
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th>title</th><th>amount</th><th>paid</th><th>priced</th><th class="num">shelfmark</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td>Iliad</td><td class="num">12.5</td><td>12,50</td><td>12,50 EUR</td><td class="num">007</td></tr>"#,
            r#"<tr><td>Anna Karenina</td><td>1.234,50</td><td>1.234,50</td><td>1.234,50 EUR</td><td class="num">012</td></tr>"#,
            r#"<tr><td>Histories</td><td class="num">71600</td><td>71600</td><td>71600 EUR</td><td class="num">105</td></tr>"#,
            r#"<tr><td>Odyssey</td><td class="null"></td><td>-9,125</td><td></td><td class="num">020</td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
    assert_eq!(
        lines(quarb::tabulate_pretty_under(&rows, None, &en, 6)),
        [
            "title          amount    paid      priced        shelfmark",
            "-------------  --------  --------  ------------  ---------",
            "Iliad          12.5      12,50     12,50 EUR           007",
            "Anna Karenina  1.234,50  1.234,50  1.234,50 EUR        012",
            "Histories      71600     71600     71600 EUR           105",
            "Odyssey                  -9,125                        020",
        ]
    );
    // the host's locale with no option of the grid's: the numbers
    // in the locale's form, no text taken for a number
    assert_eq!(
        lines(quarb::table_html(&rows, None, &|v| de.cell(v))),
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th>title</th><th>amount</th><th>paid</th><th>priced</th><th>shelfmark</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td>Iliad</td><td class="num">12,5</td><td>12,50</td><td>12,50 EUR</td><td>007</td></tr>"#,
            r#"<tr><td>Anna Karenina</td><td>1.234,50</td><td>1.234,50</td><td>1.234,50 EUR</td><td>012</td></tr>"#,
            r#"<tr><td>Histories</td><td class="num">71600</td><td>71600</td><td>71600 EUR</td><td>105</td></tr>"#,
            r#"<tr><td>Odyssey</td><td class="null"></td><td>-9,125</td><td></td><td>020</td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
    assert_eq!(
        lines(quarb::tabulate_pretty(
            &rows,
            None,
            b';',
            &|v| de.cell(v),
            6
        )),
        [
            "title          amount    paid      priced        shelfmark",
            "-------------  --------  --------  ------------  ---------",
            "Iliad          12,5      12,50     12,50 EUR     007",
            "Anna Karenina  1.234,50  1.234,50  1.234,50 EUR  012",
            "Histories      71600     71600     71600 EUR     105",
            "Odyssey                  -9,125                  020",
        ]
    );
    // no locale: no text is taken for a number
    assert_eq!(
        lines(table_html_plain(&rows, None)),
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
}

/// The two drawings of a closing `@| pretty` whose host draws the
/// table itself, under the command's options
/// (`ClosingTable::drawn`, the backlog's WI139): the digits in the
/// text grid and in the HTML grid; the grid's own locale and its
/// grouping, under which a text that writes a number stands as one;
/// a host's locale, which writes the numbers and reads no text; the
/// canonical form named, which stands before the host's; and the
/// columns named. With no option the text grid is the one `pretty`
/// draws everywhere, a numeric column to the right.
#[test]
fn a_closing_tables_two_drawings_read_its_options() {
    let text = |s: &str| Value::Str(s.into());
    let rows = vec![
        rec(&[
            ("title", text("Iliad")),
            ("amount", Value::Float(12.5)),
            ("paid", text("12,50")),
            ("third", Value::Float(12.5 / 3.0)),
        ]),
        rec(&[
            ("title", text("Anna Karenina")),
            ("amount", text("1.234,50")),
            ("paid", text("1.234,50")),
            ("third", Value::Float(7.0 / 3.0)),
        ]),
        rec(&[
            ("title", text("Histories")),
            ("amount", Value::Int(71600)),
            ("paid", text("71600")),
            ("third", Value::Float(71600.0 / 3.0)),
        ]),
    ];
    let closing = |pretty: usize, locale: Option<&str>, grouping: bool| quarb::ClosingTable {
        csv: false,
        columns: Vec::new(),
        delimiter: None,
        pretty: Some(pretty),
        locale: locale.map(str::to_string),
        grouping,
    };
    let drawn = |c: &quarb::ClosingTable, host: Option<quarb::locale::OutputLocale>| {
        let (text, html) = c.drawn(&rows, host);
        let lines = |s: String| -> Vec<String> { s.lines().map(str::to_string).collect() };
        (lines(text), lines(html))
    };
    let german = quarb::locale::for_tag("de-DE");
    // no option: six digits, no text taken for a number
    let (plain, plain_html) = drawn(&closing(6, None, false), None);
    assert_eq!(
        plain,
        [
            "title          amount    paid             third",
            "-------------  --------  --------  ------------",
            "Iliad          12.5      12,50         4.166667",
            "Anna Karenina  1.234,50  1.234,50      2.333333",
            "Histories      71600     71600     23866.666667",
        ]
    );
    assert_eq!(plain_html.join("\n"), table_html_plain(&rows, None));
    // the digits, in both grids
    let (text, html) = drawn(&closing(1, None, false), None);
    assert_eq!(
        text,
        [
            "title          amount    paid        third",
            "-------------  --------  --------  -------",
            "Iliad          12.5      12,50         4.2",
            "Anna Karenina  1.234,50  1.234,50      2.3",
            "Histories      71600     71600     23866.7",
        ]
    );
    assert_eq!(
        html,
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th>title</th><th>amount</th><th>paid</th><th class="num">third</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td>Iliad</td><td class="num">12.5</td><td>12,50</td><td class="num">4.2</td></tr>"#,
            r#"<tr><td>Anna Karenina</td><td>1.234,50</td><td>1.234,50</td><td class="num">2.3</td></tr>"#,
            r#"<tr><td>Histories</td><td class="num">71600</td><td>71600</td><td class="num">23866.7</td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
    // the grid's own locale, grouped: the numbers in its form, and
    // a text that writes one in that form a number of its column
    let (text, html) = drawn(&closing(1, Some("de-DE"), true), None);
    assert_eq!(
        text,
        [
            "title             amount      paid     third",
            "-------------  ---------  --------  --------",
            "Iliad              12,5      12,50       4,2",
            "Anna Karenina   1.234,50  1.234,50       2,3",
            "Histories      71.600     71600     23.866,7",
        ]
    );
    assert_eq!(
        html,
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th>title</th><th class="num">amount</th><th class="num">paid</th><th class="num">third</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td>Iliad</td><td class="num aligned">    12,5 </td><td class="num aligned">   12,50</td><td class="num">4,2</td></tr>"#,
            r#"<tr><td>Anna Karenina</td><td class="num aligned"> 1.234,50</td><td class="num aligned">1.234,50</td><td class="num">2,3</td></tr>"#,
            r#"<tr><td>Histories</td><td class="num aligned">71.600   </td><td class="num aligned">71600   </td><td class="num">23.866,7</td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
    // a host's locale with no option of the grid's: the numbers in
    // its form, no text taken for one
    let (text, html) = drawn(&closing(6, None, false), german);
    assert_eq!(
        text,
        [
            "title          amount    paid             third",
            "-------------  --------  --------  ------------",
            "Iliad          12,5      12,50         4,166667",
            "Anna Karenina  1.234,50  1.234,50      2,333333",
            "Histories      71600     71600     23866,666667",
        ]
    );
    assert_eq!(
        html,
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th>title</th><th>amount</th><th>paid</th><th class="num">third</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td>Iliad</td><td class="num">12,5</td><td>12,50</td><td class="num">4,166667</td></tr>"#,
            r#"<tr><td>Anna Karenina</td><td>1.234,50</td><td>1.234,50</td><td class="num">2,333333</td></tr>"#,
            r#"<tr><td>Histories</td><td class="num">71600</td><td>71600</td><td class="num">23866,666667</td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
    // the canonical form named stands before the host's
    assert_eq!(
        drawn(&closing(6, Some("C"), false), german),
        (plain, plain_html)
    );
    // the columns named
    let named = quarb::ClosingTable {
        columns: vec!["title".to_string(), "third".to_string()],
        ..closing(2, Some("de-DE"), false)
    };
    assert_eq!(
        drawn(&named, None).0,
        [
            "title             third",
            "-------------  --------",
            "Iliad              4,17",
            "Anna Karenina      2,33",
            "Histories      23866,67",
        ]
    );
}
