//! The grid of `pretty` on a page aligns what the text grid aligns
//! (the user's word of 2026-12-24: "in the browser (demo, Chrome
//! extension, Jupyter notebook), pretty should display nice HTML
//! tables. We need to make sure this alignment works there as
//! well"): a column of instants of one grain under a locale, field
//! under field; a column of numbers, mark under mark; a column of
//! quantities of one unit, mark under mark with the unit after the
//! magnitude; and a built-in currency with the decimals of its minor
//! unit. One cell holds one value. A cell whose text was filled is
//! marked `aligned`, and the engine's stylesheet sets such a cell in
//! a face of one width where the spaces count and the text does not
//! break. A column that needs no filling is marked as it was. The
//! text grids of the same queries are held in
//! `qua/tests/grid_dates.rs` and `qua/tests/grid_quantities.rs`.
use quarb_session::doc::Doc;
use quarb_session::{LocalExecutor, MemStore, Session};

const ROWS: &str = r#"{"rows": [
  {"n": 202, "iznos": 12400.0},
  {"n": 37, "iznos": 18900.5},
  {"n": 245, "iznos": 10000.01},
  {"n": 358, "iznos": 137250.0}
]}"#;

/// A day beside an amount.
const DAYS: &str = "/rows/* | %(d = 2025-12-31 + ::n * 1d; ::iznos)";
/// An instant that prints with its time.
const TIMES: &str = "/rows/* | %(t = 2025-12-31T09:05:00Z + ::n * 1d + ::n * 1min; ::n)";
/// The amounts of the use case: an identifier written as a text, a
/// column of euros, one of kilometres and one of minutes.
const AMOUNTS: &str = "/rows/* | %(placanje = \"${26070053 + ::n}\"; iznos = ::iznos * 1_EUR; \
                       put = ::n * 1.25_km; t = ::n * 1min)";

fn session() -> Session {
    Session::new(
        Box::new(LocalExecutor::new(
            Doc::parse(ROWS, "json").unwrap(),
            (1_753_500_000, 0),
            false,
        )),
        Box::new(MemStore),
    )
}

/// The HTML grid of a line that closes in `@| pretty`, by its lines.
fn grid(s: &Session, query: &str) -> Vec<String> {
    let (_, html) = s
        .eval_table(query)
        .unwrap_or_else(|e| panic!("{query}: {e:#}"));
    let html = html.unwrap_or_else(|| panic!("{query}: no grid"));
    html.lines().map(str::to_string).collect()
}

/// The rich form of a line under the session's setting, by its lines.
fn rich(s: &Session, query: &str) -> Vec<String> {
    let (_, html) = s
        .eval_rich(query)
        .unwrap_or_else(|e| panic!("{query}: {e:#}"));
    let html = html.unwrap_or_else(|| panic!("{query}: no rich form"));
    html.lines().map(str::to_string).collect()
}

/// Day under day, month under month, year under year: a number filled
/// on its left and a name on its right, as the text grid has them.
#[test]
fn a_column_of_days_stands_field_under_field() {
    let s = session();
    assert_eq!(
        grid(&s, &format!("{DAYS} @| pretty(-l=hr-HR)")),
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th>d</th><th class="num">iznos</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td class="time aligned">21. srp  2026.</td><td class="num aligned"> 12400,0 </td></tr>"#,
            r#"<tr><td class="time aligned"> 6. velj 2026.</td><td class="num aligned"> 18900,5 </td></tr>"#,
            r#"<tr><td class="time aligned"> 2. ruj  2026.</td><td class="num aligned"> 10000,01</td></tr>"#,
            r#"<tr><td class="time aligned">24. pro  2026.</td><td class="num aligned">137250,0 </td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
    assert_eq!(
        grid(&s, &format!("{DAYS} @| pretty(-l=en-US)")),
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th>d</th><th class="num">iznos</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td class="time aligned">Jul 21, 2026</td><td class="num aligned"> 12400.0 </td></tr>"#,
            r#"<tr><td class="time aligned">Feb  6, 2026</td><td class="num aligned"> 18900.5 </td></tr>"#,
            r#"<tr><td class="time aligned">Sep  2, 2026</td><td class="num aligned"> 10000.01</td></tr>"#,
            r#"<tr><td class="time aligned">Dec 24, 2026</td><td class="num aligned">137250.0 </td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
}

/// German writes every component at one width: nothing is filled, and
/// no cell of the days is marked. With no locale the days print in their
/// canonical form.
#[test]
fn a_pattern_of_one_width_is_marked_as_it_was() {
    let s = session();
    assert_eq!(
        grid(&s, &format!("{DAYS} @| pretty(-l=de-DE)")),
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th>d</th><th class="num">iznos</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td class="time">21.07.2026</td><td class="num aligned"> 12400,0 </td></tr>"#,
            r#"<tr><td class="time">06.02.2026</td><td class="num aligned"> 18900,5 </td></tr>"#,
            r#"<tr><td class="time">02.09.2026</td><td class="num aligned"> 10000,01</td></tr>"#,
            r#"<tr><td class="time">24.12.2026</td><td class="num aligned">137250,0 </td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
    assert_eq!(
        grid(&s, &format!("{DAYS} @| pretty")),
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th>d</th><th class="num">iznos</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td class="time">2026-07-21</td><td class="num aligned"> 12400.0 </td></tr>"#,
            r#"<tr><td class="time">2026-02-06</td><td class="num aligned"> 18900.5 </td></tr>"#,
            r#"<tr><td class="time">2026-09-02</td><td class="num aligned"> 10000.01</td></tr>"#,
            r#"<tr><td class="time">2026-12-24</td><td class="num aligned">137250.0 </td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
}

/// A column of instants that print with their times, the hour a number
/// and the day period a name.
#[test]
fn instants_with_their_times() {
    let s = session();
    assert_eq!(
        grid(&s, &format!("{TIMES} @| pretty(-l=hr-HR)")),
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th>t</th><th class="num">n</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td class="time aligned">21. srp  2026. 12:27:00</td><td class="num">202</td></tr>"#,
            r#"<tr><td class="time aligned"> 6. velj 2026. 09:42:00</td><td class="num">37</td></tr>"#,
            r#"<tr><td class="time aligned"> 2. ruj  2026. 13:10:00</td><td class="num">245</td></tr>"#,
            r#"<tr><td class="time aligned">24. pro  2026. 15:03:00</td><td class="num">358</td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
    assert_eq!(
        grid(&s, &format!("{TIMES} @| pretty(-l=en-US)")),
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th>t</th><th class="num">n</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td class="time aligned">Jul 21, 2026, 12:27:00 PM</td><td class="num">202</td></tr>"#,
            r#"<tr><td class="time aligned">Feb  6, 2026,  9:42:00 AM</td><td class="num">37</td></tr>"#,
            r#"<tr><td class="time aligned">Sep  2, 2026,  1:10:00 PM</td><td class="num">245</td></tr>"#,
            r#"<tr><td class="time aligned">Dec 24, 2026,  3:03:00 PM</td><td class="num">358</td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
}

/// A null cell is marked as a null is, and the others are aligned among
/// themselves. A day beside an instant with its time is two patterns,
/// and the column stands as its cells are written.
#[test]
fn a_missing_cell_and_two_grains() {
    let s = session();
    assert_eq!(
        grid(
            &s,
            "/rows/* | %(d = (::n > 100 ? 2025-12-31 + ::n * 1d : null); ::n) @| pretty(-l=hr-HR)"
        ),
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th>d</th><th class="num">n</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td class="time aligned">21. srp 2026.</td><td class="num">202</td></tr>"#,
            r#"<tr><td class="null"></td><td class="num">37</td></tr>"#,
            r#"<tr><td class="time aligned"> 2. ruj 2026.</td><td class="num">245</td></tr>"#,
            r#"<tr><td class="time aligned">24. pro 2026.</td><td class="num">358</td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
    assert_eq!(
        grid(
            &s,
            "/rows/* | %(d = (::n > 100 ? 2025-12-31 + ::n * 1d : 2025-12-31T09:05:00Z + ::n * 1d); ::n) \
             @| pretty(-l=hr-HR)"
        ),
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th>d</th><th class="num">n</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td class="time">21. srp 2026.</td><td class="num">202</td></tr>"#,
            r#"<tr><td class="time">6. velj 2026. 09:05:00</td><td class="num">37</td></tr>"#,
            r#"<tr><td class="time">2. ruj 2026.</td><td class="num">245</td></tr>"#,
            r#"<tr><td class="time">24. pro 2026.</td><td class="num">358</td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
}

/// Numbers of differing decimals are filled, each to the widest part
/// before the mark and after it. Whole numbers need no filling, and
/// stand to the right as they did.
#[test]
fn a_column_of_numbers_stands_mark_under_mark() {
    let s = session();
    assert_eq!(
        grid(&s, "/rows/* | %(::n; ::iznos) @| pretty"),
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th class="num">n</th><th class="num">iznos</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td class="num">202</td><td class="num aligned"> 12400.0 </td></tr>"#,
            r#"<tr><td class="num">37</td><td class="num aligned"> 18900.5 </td></tr>"#,
            r#"<tr><td class="num">245</td><td class="num aligned"> 10000.01</td></tr>"#,
            r#"<tr><td class="num">358</td><td class="num aligned">137250.0 </td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
    assert_eq!(
        grid(&s, "/rows/* | %(::n; ::iznos) @| pretty(-gl=hr-HR)"),
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th class="num">n</th><th class="num">iznos</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td class="num">202</td><td class="num aligned"> 12.400,0 </td></tr>"#,
            r#"<tr><td class="num">37</td><td class="num aligned"> 18.900,5 </td></tr>"#,
            r#"<tr><td class="num">245</td><td class="num aligned"> 10.000,01</td></tr>"#,
            r#"<tr><td class="num">358</td><td class="num aligned">137.250,0 </td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
}

/// The amounts of the use case: every euro amount with its two decimals,
/// which needs no filling; the kilometres filled, the unit after the
/// magnitude; the minutes to the right with the others.
#[test]
fn a_column_of_quantities_of_one_unit() {
    let s = session();
    assert_eq!(
        grid(&s, &format!("{AMOUNTS} @| pretty(-gl=hr-HR)")),
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th class="num">placanje</th><th class="num">iznos</th><th class="num">put</th><th class="num">t</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td class="num">26070255</td><td class="num">12.400,00_EUR</td><td class="num aligned">252,5_km </td><td class="num">202_min</td></tr>"#,
            r#"<tr><td class="num">26070090</td><td class="num">18.900,50_EUR</td><td class="num aligned"> 46,25_km</td><td class="num">37_min</td></tr>"#,
            r#"<tr><td class="num">26070298</td><td class="num">10.000,01_EUR</td><td class="num aligned">306,25_km</td><td class="num">245_min</td></tr>"#,
            r#"<tr><td class="num">26070411</td><td class="num">137.250,00_EUR</td><td class="num aligned">447,5_km </td><td class="num">358_min</td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
    assert_eq!(
        grid(&s, &format!("{AMOUNTS} @| pretty")),
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th>placanje</th><th class="num">iznos</th><th class="num">put</th><th class="num">t</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td>26070255</td><td class="num">12400.00_EUR</td><td class="num aligned">252.5_km </td><td class="num">202_min</td></tr>"#,
            r#"<tr><td>26070090</td><td class="num">18900.50_EUR</td><td class="num aligned"> 46.25_km</td><td class="num">37_min</td></tr>"#,
            r#"<tr><td>26070298</td><td class="num">10000.01_EUR</td><td class="num aligned">306.25_km</td><td class="num">245_min</td></tr>"#,
            r#"<tr><td>26070411</td><td class="num">137250.00_EUR</td><td class="num aligned">447.5_km </td><td class="num">358_min</td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
}

/// None for the yen and no digit dropped, three for the Kuwaiti dinar.
/// Two units in one column are no column of one unit: each is drawn with
/// its decimals and nothing is filled.
#[test]
fn a_currency_has_the_decimals_of_its_minor_unit() {
    let s = session();
    assert_eq!(
        grid(
            &s,
            "/rows/* | %(jen = ::iznos * 1_JPY; dinar = ::iznos * 1_KWD) @| pretty(-gl=hr-HR)"
        ),
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th class="num">jen</th><th class="num">dinar</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td class="num aligned"> 12.400_JPY   </td><td class="num">12.400,000_KWD</td></tr>"#,
            r#"<tr><td class="num aligned"> 18.900,5_JPY </td><td class="num">18.900,500_KWD</td></tr>"#,
            r#"<tr><td class="num aligned"> 10.000,01_JPY</td><td class="num">10.000,010_KWD</td></tr>"#,
            r#"<tr><td class="num aligned">137.250_JPY   </td><td class="num">137.250,000_KWD</td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
    assert_eq!(
        grid(
            &s,
            "/rows/* | %(iznos = (::n > 100 ? ::iznos * 1_EUR : ::iznos * 1_USD)) @| pretty"
        ),
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th class="num">iznos</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td class="num">12400.00_EUR</td></tr>"#,
            r#"<tr><td class="num">18900.50_USD</td></tr>"#,
            r#"<tr><td class="num">10000.01_EUR</td></tr>"#,
            r#"<tr><td class="num">137250.00_EUR</td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
}

/// Under the command's own locale a text that writes a quantity in the
/// locale's form stands to the right as a quantity does, its header with
/// it. With no locale a text is a text.
#[test]
fn a_text_that_writes_a_quantity_stands_as_one() {
    let s = session();
    let written = "/rows/* | %(::n; iznos = (::iznos * 1_EUR | nfmt(hr-HR; --decimals=0)))";
    assert_eq!(
        grid(&s, &format!("{written} @| pretty(-l=hr-HR)")),
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th class="num">n</th><th class="num">iznos</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td class="num">202</td><td class="num">12.400_EUR</td></tr>"#,
            r#"<tr><td class="num">37</td><td class="num">18.901_EUR</td></tr>"#,
            r#"<tr><td class="num">245</td><td class="num">10.000_EUR</td></tr>"#,
            r#"<tr><td class="num">358</td><td class="num">137.250_EUR</td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
    assert_eq!(
        grid(&s, &format!("{written} @| pretty")),
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th class="num">n</th><th>iznos</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td class="num">202</td><td>12.400_EUR</td></tr>"#,
            r#"<tr><td class="num">37</td><td>18.901_EUR</td></tr>"#,
            r#"<tr><td class="num">245</td><td>10.000_EUR</td></tr>"#,
            r#"<tr><td class="num">358</td><td>137.250_EUR</td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
}

/// The rich form of a table value aligns its columns as the closing grid
/// does, and under `always` so does a list of records. A bare record's
/// currency has its decimals.
#[test]
fn a_table_value_and_a_list_of_records() {
    let s = session();
    s.set_pretty(quarb::PrettyMode::Structures);
    assert_eq!(
        rich(&s, "/rows/* | %(::n; ::iznos; put = ::n * 1.25_km) @| #"),
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th class="num"><span class="title">n</span> <span class="type">int</span></th><th class="num"><span class="title">iznos</span> <span class="type">float</span></th><th class="num"><span class="title">put</span> <span class="type">quantity</span></th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td class="num">202</td><td class="num aligned"> 12400.0 </td><td class="num aligned">252.5_km </td></tr>"#,
            r#"<tr><td class="num">37</td><td class="num aligned"> 18900.5 </td><td class="num aligned"> 46.25_km</td></tr>"#,
            r#"<tr><td class="num">245</td><td class="num aligned"> 10000.01</td><td class="num aligned">306.25_km</td></tr>"#,
            r#"<tr><td class="num">358</td><td class="num aligned">137250.0 </td><td class="num aligned">447.5_km </td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
    s.set_pretty(quarb::PrettyMode::Always);
    assert_eq!(
        rich(
            &s,
            "= @(%(a = 12.5; b = 12400_EUR); %(a = 1234.25; b = 18900.5_EUR))"
        ),
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th class="num">a</th><th class="num">b</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td class="num aligned">  12.5 </td><td class="num">12400.00_EUR</td></tr>"#,
            r#"<tr><td class="num aligned">1234.25</td><td class="num">18900.50_EUR</td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
    assert_eq!(
        rich(&s, "= %(a = 12400_EUR; j = 500_JPY)"),
        [
            r#"<table class="quarb-table">"#,
            r#"<thead>"#,
            r#"<tr><th>field</th><th class="num">value</th></tr>"#,
            r#"</thead>"#,
            r#"<tbody>"#,
            r#"<tr><td>a</td><td class="num">12400.00_EUR</td></tr>"#,
            r#"<tr><td>j</td><td class="num">500_JPY</td></tr>"#,
            r#"</tbody>"#,
            r#"</table>"#,
        ]
    );
}
