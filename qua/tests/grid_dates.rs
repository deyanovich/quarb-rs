//! A column of instants in a grid, under a locale, is aligned
//! component by component (the user's ruling of 2026-12-24, typed to
//! the documents' session: "Yes, date alignment in this gate"; the
//! specification's "The stream as a table"): each component that the
//! locale's pattern writes is as wide as the widest of its kind in
//! the column, a number filled on its left and a name on its right,
//! and the pattern's own characters stand as they are. A pattern of
//! one width gains no space, a column of two grains stands as its
//! cells are written, and the canonical form is untouched. Through
//! the pin dev-d1adffa7 such a column stood flush left as a text
//! does, `2. stu 2026.` over `10. pro 2026.`.
//!
//! Every text held here is what the tool printed when this was
//! built.

use std::path::PathBuf;
use std::process::{Command, Stdio};

fn rows(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-grid-dates-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("rows.json"),
        r#"{"rows": [{"n": 202, "iznos": 12400.0}, {"n": 37, "iznos": 18900.5}, {"n": 245, "iznos": 10000.01}, {"n": 358, "iznos": 137250.0}]}"#,
    )
    .unwrap();
    dir
}

fn prints(tag: &str, args: &[&str]) -> String {
    let dir = rows(tag);
    let out = Command::new(env!("CARGO_BIN_EXE_qua"))
        .args(args)
        .arg("rows.json")
        .current_dir(&dir)
        .env("QUARB_LOCALE", "C")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success() && out.stderr.is_empty(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim_end().to_string()
}

/// `pretty(-l=hr-HR)`: day under day, month under month, year under year.
#[test]
fn days_under_croatian() {
    assert_eq!(
        prints(
            "days_under_croatian",
            &["/rows/* | %(d = 2025-12-31 + ::n * 1d; ::iznos) @| pretty(-l=hr-HR)"]
        ),
        [
            "d                   iznos",
            "--------------  ---------",
            "21. srp  2026.   12400,0",
            " 6. velj 2026.   18900,5",
            " 2. ruj  2026.   10000,01",
            "24. pro  2026.  137250,0",
        ]
        .join("\n")
    );
}

/// `pretty(-l=en-US)`: day under day, month under month, year under year.
#[test]
fn days_under_american() {
    assert_eq!(
        prints(
            "days_under_american",
            &["/rows/* | %(d = 2025-12-31 + ::n * 1d; ::iznos) @| pretty(-l=en-US)"]
        ),
        [
            "d                 iznos",
            "------------  ---------",
            "Jul 21, 2026   12400.0",
            "Feb  6, 2026   18900.5",
            "Sep  2, 2026   10000.01",
            "Dec 24, 2026  137250.0",
        ]
        .join("\n")
    );
}

/// `pretty(-l=en-GB)`: day under day, month under month, year under year.
#[test]
fn days_under_british() {
    assert_eq!(
        prints(
            "days_under_british",
            &["/rows/* | %(d = 2025-12-31 + ::n * 1d; ::iznos) @| pretty(-l=en-GB)"]
        ),
        [
            "d                 iznos",
            "------------  ---------",
            "21 Jul  2026   12400.0",
            " 6 Feb  2026   18900.5",
            " 2 Sept 2026   10000.01",
            "24 Dec  2026  137250.0",
        ]
        .join("\n")
    );
}

/// `pretty(-l=fr-FR)`: day under day, month under month, year under year.
#[test]
fn days_under_french() {
    assert_eq!(
        prints(
            "days_under_french",
            &["/rows/* | %(d = 2025-12-31 + ::n * 1d; ::iznos) @| pretty(-l=fr-FR)"]
        ),
        [
            "d                  iznos",
            "-------------  ---------",
            "21 juil. 2026   12400,0",
            " 6 févr. 2026   18900,5",
            " 2 sept. 2026   10000,01",
            "24 déc.  2026  137250,0",
        ]
        .join("\n")
    );
}

/// `pretty(-l=ru-RU)`: day under day, month under month, year under year.
#[test]
fn days_under_russian() {
    assert_eq!(
        prints(
            "days_under_russian",
            &["/rows/* | %(d = 2025-12-31 + ::n * 1d; ::iznos) @| pretty(-l=ru-RU)"]
        ),
        [
            "d                     iznos",
            "----------------  ---------",
            "21 июл.  2026 г.   12400,0",
            " 6 февр. 2026 г.   18900,5",
            " 2 сент. 2026 г.   10000,01",
            "24 дек.  2026 г.  137250,0",
        ]
        .join("\n")
    );
}

/// German writes every component at one width, and so does Japanese.
#[test]
fn a_pattern_of_one_width_gains_no_space() {
    assert_eq!(
        prints(
            "a_pattern_of_one_width_gains_no_space",
            &["/rows/* | %(d = 2025-12-31 + ::n * 1d; ::iznos) @| pretty(-l=de-DE)"]
        ),
        [
            "d               iznos",
            "----------  ---------",
            "21.07.2026   12400,0",
            "06.02.2026   18900,5",
            "02.09.2026   10000,01",
            "24.12.2026  137250,0",
        ]
        .join("\n")
    );
}

/// The same of Japanese.
#[test]
fn a_pattern_of_one_width_in_japanese() {
    assert_eq!(
        prints(
            "a_pattern_of_one_width_in_japanese",
            &["/rows/* | %(d = 2025-12-31 + ::n * 1d; ::iznos) @| pretty(-l=ja-JP)"]
        ),
        [
            "d               iznos",
            "----------  ---------",
            "2026/07/21   12400.0",
            "2026/02/06   18900.5",
            "2026/09/02   10000.01",
            "2026/12/24  137250.0",
        ]
        .join("\n")
    );
}

/// A column of instants that print with their times.
#[test]
fn instants_with_their_times() {
    assert_eq!(
        prints(
            "instants_with_their_times",
            &[
                "/rows/* | %(t = 2025-12-31T09:05:00Z + ::n * 1d + ::n * 1min; ::iznos) @| pretty(-l=hr-HR)"
            ]
        ),
        [
            "t                            iznos",
            "-----------------------  ---------",
            "21. srp  2026. 12:27:00   12400,0",
            " 6. velj 2026. 09:42:00   18900,5",
            " 2. ruj  2026. 13:10:00   10000,01",
            "24. pro  2026. 15:03:00  137250,0",
        ]
        .join("\n")
    );
}

/// The hour is a number and the day period a name.
#[test]
fn a_twelve_hour_clock() {
    assert_eq!(
        prints(
            "a_twelve_hour_clock",
            &[
                "/rows/* | %(t = 2025-12-31T09:05:00Z + ::n * 1d + ::n * 1min; ::iznos) @| pretty(-l=en-US)"
            ]
        ),
        [
            "t                              iznos",
            "-------------------------  ---------",
            "Jul 21, 2026, 12:27:00 PM   12400.0",
            "Feb  6, 2026,  9:42:00 AM   18900.5",
            "Sep  2, 2026,  1:10:00 PM   10000.01",
            "Dec 24, 2026,  3:03:00 PM  137250.0",
        ]
        .join("\n")
    );
}

/// A day beside an instant with its time: two patterns, and the column stands as its cells are written.
#[test]
fn two_grains_stand_as_written() {
    assert_eq!(
        prints(
            "two_grains_stand_as_written",
            &[
                "/rows/* | %(d = (::n > 100 ? 2025-12-31 + ::n * 1d : 2025-12-31T09:05:00Z + ::n * 1d); ::iznos) @| pretty(-l=hr-HR)"
            ]
        ),
        [
            "d                           iznos",
            "----------------------  ---------",
            "21. srp 2026.            12400,0",
            "6. velj 2026. 09:05:00   18900,5",
            "2. ruj 2026.             10000,01",
            "24. pro 2026.           137250,0",
        ]
        .join("\n")
    );
}

/// A null cell is empty, and the others are aligned among themselves.
#[test]
fn a_missing_cell_stays_empty() {
    assert_eq!(
        prints(
            "a_missing_cell_stays_empty",
            &[
                "/rows/* | %(d = (::n > 100 ? 2025-12-31 + ::n * 1d : null); ::iznos) @| pretty(-l=hr-HR)"
            ]
        ),
        [
            "d                  iznos",
            "-------------  ---------",
            "21. srp 2026.   12400,0",
            "                18900,5",
            " 2. ruj 2026.   10000,01",
            "24. pro 2026.  137250,0",
        ]
        .join("\n")
    );
}

/// With no locale the days print in their canonical form.
#[test]
fn the_canonical_form_is_untouched() {
    assert_eq!(
        prints(
            "the_canonical_form_is_untouched",
            &["/rows/* | %(d = 2025-12-31 + ::n * 1d; ::iznos) @| pretty"]
        ),
        [
            "d               iznos",
            "----------  ---------",
            "2026-07-21   12400.0",
            "2026-02-06   18900.5",
            "2026-09-02   10000.01",
            "2026-12-24  137250.0",
        ]
        .join("\n")
    );
}

/// The run's locale aligns the column as the command's own does.
#[test]
fn under_the_runs_locale() {
    assert_eq!(
        prints(
            "under_the_runs_locale",
            &[
                "--locale",
                "hr-HR",
                "/rows/* | %(d = 2025-12-31 + ::n * 1d; ::iznos) @| pretty"
            ]
        ),
        [
            "d                   iznos",
            "--------------  ---------",
            "21. srp  2026.   12400,0",
            " 6. velj 2026.   18900,5",
            " 2. ruj  2026.   10000,01",
            "24. pro  2026.  137250,0",
        ]
        .join("\n")
    );
}

/// `--pretty` draws what `@| pretty` draws.
#[test]
fn under_the_flag() {
    assert_eq!(
        prints(
            "under_the_flag",
            &[
                "--locale",
                "hr-HR",
                "--pretty",
                "/rows/* | %(d = 2025-12-31 + ::n * 1d; ::iznos)"
            ]
        ),
        [
            "d                   iznos",
            "--------------  ---------",
            "21. srp  2026.   12400,0",
            " 6. velj 2026.   18900,5",
            " 2. ruj  2026.   10000,01",
            "24. pro  2026.  137250,0",
        ]
        .join("\n")
    );
}

/// A CSV cell takes no filling.
#[test]
fn a_csv_cell_is_the_value_as_written() {
    assert_eq!(
        prints(
            "a_csv_cell_is_the_value_as_written",
            &[
                "--locale",
                "hr-HR",
                "/rows/* | %(d = 2025-12-31 + ::n * 1d; ::iznos) @| csv"
            ]
        ),
        [
            "d;iznos",
            "21. srp 2026.;12400,0",
            "6. velj 2026.;18900,5",
            "2. ruj 2026.;10000,01",
            "24. pro 2026.;137250,0",
        ]
        .join("\n")
    );
}

/// `| pretty` on one record draws no grid, and its day is as written.
#[test]
fn a_record_drawn_by_itself_is_untouched() {
    assert_eq!(
        prints(
            "a_record_drawn_by_itself_is_untouched",
            &["/rows/* | %(d = 2025-12-31 + ::n * 1d; ::iznos) | pretty(-l=hr-HR)"]
        ),
        [
            "%(d = 21. srp 2026.;",
            "  iznos = 12400,0)",
            "%(d = 6. velj 2026.;",
            "  iznos = 18900,5)",
            "%(d = 2. ruj 2026.;",
            "  iznos = 10000,01)",
            "%(d = 24. pro 2026.;",
            "  iznos = 137250,0)",
        ]
        .join("\n")
    );
}

/// The column last in the grid, beside grouped amounts.
#[test]
fn a_last_column_of_days() {
    assert_eq!(
        prints(
            "a_last_column_of_days",
            &["/rows/* | %(::iznos; d = 2025-12-31 + ::n * 1d) @| pretty(-gl=hr-HR)"]
        ),
        [
            "     iznos  d",
            "----------  --------------",
            " 12.400,0   21. srp  2026.",
            " 18.900,5    6. velj 2026.",
            " 10.000,01   2. ruj  2026.",
            "137.250,0   24. pro  2026.",
        ]
        .join("\n")
    );
}
