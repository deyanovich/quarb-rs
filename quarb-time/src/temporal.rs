//! The temporal fragment: ISO-8601 parsing and formatting, and the
//! civil-calendar arithmetic behind `Value::Instant` and the span of
//! time, the quantity of dimension T.
//!
//! An instant is a point on the UTC timeline (seconds + nanoseconds
//! since the epoch); a source's UTC offset is preserved for display
//! only and never affects comparison. Everything here is hand-rolled
//! (Hinnant's civil-calendar algorithms) — no clock is ever read, so
//! queries stay deterministic.

/// Days since 1970-01-01 for a civil date (proleptic Gregorian).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400; // [0, 399]
    let mp = (m + 9) % 12; // Mar=0 .. Feb=11
    let doy = (153 * mp as i64 + 2) / 5 + d as i64 - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146097 + doe - 719468
}

/// An instant moved by whole calendar months (spec: The calendar
/// offset; the user's ruling of 2026-11-29: `1y` "should increment
/// the year in an instant by 1"): its day and its time of day kept,
/// read at `offset_min` (UTC where none is written); a day the
/// target month lacks becomes that month's last day
/// (`2024-02-29` and twelve months is `2025-02-28`). `None` past the
/// years a period may name.
pub fn shift_months(secs: i64, offset_min: Option<i16>, months: i64) -> Option<i64> {
    let off = offset_min.unwrap_or(0) as i64 * 60;
    let local = secs.checked_add(off)?;
    let (day, time) = (local.div_euclid(86_400), local.rem_euclid(86_400));
    let (y, m, d) = civil_from_days(day);
    let total = y
        .checked_mul(12)?
        .checked_add(m as i64 - 1)?
        .checked_add(months)?;
    let (y, m) = (total.div_euclid(12), total.rem_euclid(12) as u32 + 1);
    if !(-999_999..=999_999).contains(&y) {
        return None;
    }
    let last = (days_from_civil(if m == 12 { y + 1 } else { y }, m % 12 + 1, 1)
        - days_from_civil(y, m, 1)) as u32;
    days_from_civil(y, m, d.min(last))
        .checked_mul(86_400)?
        .checked_add(time)?
        .checked_sub(off)
}

/// Civil date (year, month, day) for days since 1970-01-01.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32; // [1, 12]
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// The civil components of an instant: (year, month, day, hour,
/// minute, second), in UTC.
pub fn components(secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    (
        y,
        m,
        d,
        (rem / 3600) as u32,
        (rem % 3600 / 60) as u32,
        (rem % 60) as u32,
    )
}

/// ISO weekday, 1 = Monday .. 7 = Sunday.
pub fn weekday(secs: i64) -> u32 {
    let days = secs.div_euclid(86400);
    ((days + 3).rem_euclid(7) + 1) as u32
}

/// Days in civil month `m` (1..=12) of year `y`, proleptic
/// Gregorian; February follows the module's own leap rule. Used to
/// reject an out-of-range day before it silently normalizes onto a
/// different date. Returns 0 for an out-of-range month.
fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap = days_from_civil(y + 1, 1, 1) - days_from_civil(y, 1, 1) == 366;
            if leap { 29 } else { 28 }
        }
        _ => 0,
    }
}

/// Parse ISO-8601: `YYYY-MM-DD`, optionally `T` (or space) and
/// `HH:MM[:SS[.frac]]`, optionally `Z` or `±HH[:]MM`. Returns UTC
/// (secs, nanos) and the source offset in minutes where one was
/// written.
pub fn parse_iso(s: &str) -> Option<(i64, u32, Option<i16>)> {
    let s = s.trim();
    let b = s.as_bytes();
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    // Digits only: `str::parse` would take a sign (`2024-+1-+5`).
    let digits = |r: std::ops::Range<usize>| -> Option<&str> {
        s.get(r).filter(|p| p.bytes().all(|b| b.is_ascii_digit()))
    };
    let year: i64 = digits(0..4)?.parse().ok()?;
    let month: u32 = digits(5..7)?.parse().ok()?;
    let day: u32 = digits(8..10)?.parse().ok()?;
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    let mut secs = days_from_civil(year, month, day) * 86400;
    let mut nanos = 0u32;
    let mut offset: Option<i16> = None;
    let rest = &s[10..];
    if !rest.is_empty() {
        let rb = rest.as_bytes();
        if rb[0] != b'T' && rb[0] != b' ' {
            return None;
        }
        let t = &rest[1..];
        if t.len() < 5 || t.as_bytes()[2] != b':' {
            return None;
        }
        let two = |r: std::ops::Range<usize>| -> Option<i64> {
            t.get(r)
                .filter(|p| p.bytes().all(|b| b.is_ascii_digit()))?
                .parse()
                .ok()
        };
        let hour: i64 = two(0..2)?;
        let minute: i64 = two(3..5)?;
        if hour > 23 || minute > 59 {
            return None;
        }
        secs += hour * 3600 + minute * 60;
        let mut i = 5;
        if t.len() >= 8 && t.as_bytes()[5] == b':' {
            let second: i64 = two(6..8)?;
            if second > 60 {
                return None;
            }
            secs += second;
            i = 8;
            if t.len() > i && t.as_bytes()[i] == b'.' {
                let frac_start = i + 1;
                let mut frac_end = frac_start;
                while frac_end < t.len() && t.as_bytes()[frac_end].is_ascii_digit() {
                    frac_end += 1;
                }
                if frac_end == frac_start {
                    return None;
                }
                let digits = &t[frac_start..frac_end.min(frac_start + 9)];
                let mut n: u32 = digits.parse().ok()?;
                for _ in digits.len()..9 {
                    n *= 10;
                }
                nanos = n;
                i = frac_end;
            }
        }
        let tz = &t[i..];
        if !tz.is_empty() {
            if tz == "Z" || tz == "z" {
                offset = Some(0);
            } else {
                let sign = match tz.as_bytes()[0] {
                    b'+' => 1i32,
                    b'-' => -1i32,
                    _ => return None,
                };
                let body = &tz[1..];
                let two = |r: std::ops::Range<usize>| -> Option<i32> {
                    body.get(r)
                        .filter(|p| p.bytes().all(|b| b.is_ascii_digit()))?
                        .parse()
                        .ok()
                };
                let (oh, om) = match body.len() {
                    2 => (two(0..2)?, 0),
                    4 => (two(0..2)?, two(2..4)?),
                    5 if body.as_bytes()[2] == b':' => (two(0..2)?, two(3..5)?),
                    _ => return None,
                };
                if oh > 23 || om > 59 {
                    return None;
                }
                let minutes = sign * (oh * 60 + om);
                secs -= minutes as i64 * 60; // normalize to UTC
                offset = Some(minutes as i16);
            }
        }
    }
    Some((secs, nanos, offset))
}

/// Parse the compact ISO-8601 basic UTC form, exactly
/// `YYYYMMDDTHHmmSSZ` (16 characters fixed-width) — the shape kaiv
/// writes for provenance timestamps. A bridge for kaiv-side data
/// only; Quarb's own literal grammar stays dashed-extended
/// (`parse_iso`). Returns UTC (secs, 0 nanos, `Some(0)` offset).
pub fn parse_iso_compact(s: &str) -> Option<(i64, u32, Option<i16>)> {
    let b = s.as_bytes();
    if b.len() != 16
        || b[8] != b'T'
        || b[15] != b'Z'
        || !b[..8].iter().all(u8::is_ascii_digit)
        || !b[9..15].iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    let year: i64 = s.get(0..4)?.parse().ok()?;
    let month: u32 = s.get(4..6)?.parse().ok()?;
    let day: u32 = s.get(6..8)?.parse().ok()?;
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    let hour: i64 = s.get(9..11)?.parse().ok()?;
    let minute: i64 = s.get(11..13)?.parse().ok()?;
    let second: i64 = s.get(13..15)?.parse().ok()?;
    if hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let secs = days_from_civil(year, month, day) * 86400 + hour * 3600 + minute * 60 + second;
    Some((secs, 0, Some(0)))
}

/// A year as ISO 8601 writes it: four digits at the least, and a
/// year before the year 0 its sign and then the four (`-0044`), as
/// the period prints its year. (The width counted the sign: the year
/// -1 printed `-001`, three digits, which nothing reads. The review of
/// 2026-12-17, values B7.)
pub fn iso_year(y: i64) -> String {
    if y < 0 {
        format!("-{:04}", y.unsigned_abs())
    } else {
        format!("{y:04}")
    }
}

/// Whether an instant prints at the day: a midnight instant with no
/// offset, which the canonical form writes as a bare date
/// ([`format_instant`]). An instant holds no memory of how it was
/// written, and reads at the grain it prints at (spec: The calendar
/// coercion).
pub fn prints_at_day(secs: i64, nanos: u32, offset: Option<i16>) -> bool {
    offset.is_none() && nanos == 0 && secs.rem_euclid(86_400) == 0
}

/// Format an instant as ISO-8601. The preserved offset shifts the
/// displayed wall clock and prints as `±HH:MM` (`Z` for zero); with
/// no offset the instant prints in UTC without a designator, and a
/// midnight instant with no sub-day parts prints as a bare date.
pub fn format_instant(secs: i64, nanos: u32, offset: Option<i16>) -> String {
    let shift = offset.unwrap_or(0) as i64 * 60;
    // Saturating: display must not abort on an instant minted near
    // the i64 rim (adapters can hand us any epoch).
    let local = secs.saturating_add(shift);
    let (y, mo, d, h, mi, s) = components(local);
    let date = format!("{}-{mo:02}-{d:02}", iso_year(y));
    let subday = h != 0 || mi != 0 || s != 0 || nanos != 0 || offset.is_some();
    if !subday {
        return date;
    }
    let mut out = format!("{date}T{h:02}:{mi:02}:{s:02}");
    if nanos != 0 {
        let frac = format!("{nanos:09}");
        out.push('.');
        out.push_str(frac.trim_end_matches('0'));
    }
    match offset {
        None => {}
        Some(0) => out.push('Z'),
        Some(m) => {
            let sign = if m < 0 { '-' } else { '+' };
            let m = m.unsigned_abs();
            out.push_str(&format!("{sign}{:02}:{:02}", m / 60, m % 60));
        }
    }
    out
}

/// Format a duration as ISO-8601: `P{d}DT{h}H{m}M{s}S`, zero parts
/// omitted, `PT0S` for zero, a leading `-` for negative durations.
pub fn format_duration(secs: i64, nanos: u32) -> String {
    let neg = secs < 0;
    // Compute the magnitude in i128 so `secs == i64::MIN` cannot
    // overflow (negating or abs-ing it does not fit in i64).
    let (mut s, n): (i128, u32) = if secs < 0 && nanos > 0 {
        (-(secs as i128) - 1, 1_000_000_000 - nanos)
    } else {
        ((secs as i128).abs(), nanos)
    };
    let days = s / 86400;
    s %= 86400;
    let hours = s / 3600;
    s %= 3600;
    let minutes = s / 60;
    s %= 60;
    let mut out = String::from(if neg { "-P" } else { "P" });
    if days != 0 {
        out.push_str(&format!("{days}D"));
    }
    let frac = if n != 0 {
        let f = format!("{n:09}");
        format!(".{}", f.trim_end_matches('0'))
    } else {
        String::new()
    };
    if hours != 0 || minutes != 0 || s != 0 || n != 0 || days == 0 {
        out.push('T');
        if hours != 0 {
            out.push_str(&format!("{hours}H"));
        }
        if minutes != 0 {
            out.push_str(&format!("{minutes}M"));
        }
        if s != 0 || n != 0 || (hours == 0 && minutes == 0 && days == 0) {
            out.push_str(&format!("{s}{frac}S"));
        }
    }
    out
}

const NS: i128 = 1_000_000_000;

/// Scale a decimal component (`5`, `1.5`) by a nanosecond unit,
/// exactly for the integer part, truncating the fraction below a
/// nanosecond.
fn scale_component(num: &str, ns_per: i128) -> Option<i128> {
    let (int_s, frac_s) = match num.split_once('.') {
        Some((a, b)) => (a, b),
        None => (num, ""),
    };
    if int_s.is_empty() && frac_s.is_empty() {
        return None;
    }
    let int_v: i128 = if int_s.is_empty() {
        0
    } else {
        int_s.parse().ok()?
    };
    let mut total = int_v.checked_mul(ns_per)?;
    if !frac_s.is_empty() {
        if !frac_s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let digits = &frac_s[..frac_s.len().min(18)];
        let val: i128 = digits.parse().ok()?;
        let denom = 10i128.checked_pow(digits.len() as u32)?;
        total = total.checked_add(val.checked_mul(ns_per)? / denom)?;
    }
    Some(total)
}

/// An ISO-8601 duration body (`P5DT3H5M`, `PT0.5S`, `P2W`), as
/// total nanoseconds. Months and years are refused — calendar
/// notions, not fixed spans.
fn parse_iso_duration(s: &str) -> Option<i128> {
    let b = s.as_bytes();
    if b.is_empty() || (b[0] != b'P' && b[0] != b'p') {
        return None;
    }
    let mut i = 1;
    let mut in_time = false;
    let mut total: i128 = 0;
    let mut any = false;
    while i < b.len() {
        if b[i] == b'T' || b[i] == b't' {
            if in_time {
                return None;
            }
            in_time = true;
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
            i += 1;
        }
        if i == start || i >= b.len() {
            return None;
        }
        let num = &s[start..i];
        let unit = b[i].to_ascii_uppercase();
        i += 1;
        let ns_per: i128 = match (unit, in_time) {
            (b'W', false) => 604_800 * NS,
            (b'D', false) => 86_400 * NS,
            (b'H', true) => 3_600 * NS,
            (b'M', true) => 60 * NS,
            (b'S', true) => NS,
            _ => return None,
        };
        total = total.checked_add(scale_component(num, ns_per)?)?;
        any = true;
    }
    if !any {
        return None;
    }
    Some(total)
}

/// A systemd time-span body (`5d 3h 5min`, `5d3h5min`, `1.5h`), as
/// total nanoseconds: decimal components glued to (or spaced from)
/// unit names, whitespace between components optional, summing in
/// any order. Units (with long forms): ns us ms s m h d w — no
/// months or years (calendar notions), and no default unit (a bare
/// number is not a span). Every locale's duration designations
/// ([`crate::durnames`]: `сут ч мин`, `Tg. Std. Min.`, `天 小时`,
/// `j`, `giorni`, …) read always, so the mixed form any output
/// locale prints reads back under any locale; a number-less form
/// (Arabic's one and two days) carries its count.
fn parse_systemd_span(s: &str) -> Option<i128> {
    let mut rest = s.trim_start();
    let mut total: i128 = 0;
    let mut any = false;
    while !rest.is_empty() {
        let num_end = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(rest.len());
        let num = &rest[..num_end];
        rest = rest[num_end..].trim_start();
        // A unit with no number before it is a span only where the
        // designation carries its own count (Arabic's one day,
        // `يوم`). Any other text is known for no span here, before
        // the table of every language's designations is walked: a
        // word beside a word is asked this in every comparison of
        // two texts, and a word that opened like some unit (`w…`,
        // `m…`) walked the whole table to be told no.
        if num.is_empty() && !opens_a_counted_designation(rest) {
            return None;
        }
        let (unit_ns, len, implied) = match_span_unit(rest)?;
        rest = rest[len..].trim_start();
        let count = match (num.is_empty(), implied) {
            (false, _) => num,
            (true, Some(n)) => n,
            (true, None) => return None, // a unit without a number
        };
        total = total.checked_add(scale_component(count, unit_ns)?)?;
        any = true;
    }
    if !any {
        return None;
    }
    Some(total)
}

/// Whether `rest` opens with the first character, case folded, of a
/// designation that carries its own count: the only way a unit with
/// no number before it is a span ([`parse_systemd_span`]). The test
/// [`match_span_unit`] makes of every designation's first character,
/// kept to the counted ones.
fn opens_a_counted_designation(rest: &str) -> bool {
    static OPENERS: std::sync::OnceLock<Vec<char>> = std::sync::OnceLock::new();
    let openers = OPENERS.get_or_init(|| {
        let mut firsts: Vec<char> = crate::durnames::designations()
            .iter()
            .filter(|(_, _, implied)| implied.is_some())
            .filter_map(|(text, ..)| text.chars().next())
            .filter_map(|c| c.to_lowercase().next())
            .collect();
        firsts.sort_unstable();
        firsts.dedup();
        firsts
    });
    let Some(first) = rest.chars().next() else {
        return false;
    };
    let folded = if first.is_ascii() {
        first.to_ascii_lowercase()
    } else {
        match first.to_lowercase().next() {
            Some(c) => c,
            None => return false,
        }
    };
    openers.binary_search(&folded).is_ok()
}

/// The unit at the start of `rest`: its nanoseconds, the matched
/// byte length, and the count a number-less form implies. The
/// longest spelling wins (`Min.` before `min`, `dias` before `d`),
/// case folded.
fn match_span_unit(rest: &str) -> Option<(i128, usize, Option<&'static str>)> {
    const LATIN: &[(&str, i128)] = &[
        ("ns", 1),
        ("nsec", 1),
        ("us", 1_000),
        ("usec", 1_000),
        ("ms", 1_000_000),
        ("msec", 1_000_000),
        ("s", NS),
        ("sec", NS),
        ("second", NS),
        ("seconds", NS),
        // SI discipline: bare `m` is meters (the quantity
        // fragment), never minutes — `min` is the only short
        // minute unit (2026-07-12 ruling).
        ("min", 60 * NS),
        ("minute", 60 * NS),
        ("minutes", 60 * NS),
        ("h", 3_600 * NS),
        ("hr", 3_600 * NS),
        ("hour", 3_600 * NS),
        ("hours", 3_600 * NS),
        ("d", 86_400 * NS),
        ("day", 86_400 * NS),
        ("days", 86_400 * NS),
        ("w", 604_800 * NS),
        ("week", 604_800 * NS),
        ("weeks", 604_800 * NS),
    ];
    const UNIT_NS: [i128; 7] = [86_400 * NS, 3_600 * NS, 60 * NS, NS, 1_000_000, 1_000, 1];
    // The characters a spelling opens with, folded: a text that opens
    // with none of them names no unit, and is not tried against the
    // eighty spellings. Every text a sort or a fold keys by
    // passes here on its way to being plain text (a path, a name, an
    // ISO date after its year); the trial was a quarter of the fold
    // of a million rows by a route.
    static OPENERS: std::sync::OnceLock<Vec<char>> = std::sync::OnceLock::new();
    let openers = OPENERS.get_or_init(|| {
        let mut firsts: Vec<char> = LATIN
            .iter()
            .map(|(text, _)| *text)
            .chain(
                crate::durnames::designations()
                    .iter()
                    .map(|(t, ..)| t.as_str()),
            )
            .filter_map(|text| text.chars().next())
            .filter_map(|c| c.to_lowercase().next())
            .collect();
        firsts.sort_unstable();
        firsts.dedup();
        firsts
    });
    let first = rest.chars().next()?;
    let folded = if first.is_ascii() {
        first.to_ascii_lowercase()
    } else {
        first.to_lowercase().next()?
    };
    if openers.binary_search(&folded).is_err() {
        return None;
    }
    let mut best: Option<(i128, usize, Option<&'static str>)> = None;
    let mut best_chars = 0;
    for (text, ns) in LATIN {
        if let Some(len) = prefix_fold(rest, text) {
            let chars = text.chars().count();
            if chars > best_chars {
                best = Some((*ns, len, None));
                best_chars = chars;
            }
        }
    }
    for (text, unit, implied) in crate::durnames::designations() {
        if let Some(len) = prefix_fold(rest, text) {
            let chars = text.chars().count();
            // A word written both with and without a number (Arabic's
            // one day, `يوم`): the number-less form carries its count
            // and wins the tie.
            let counted_tie = chars == best_chars
                && implied.is_some()
                && best.is_some_and(|(_, _, i)| i.is_none());
            if chars > best_chars || counted_tie {
                let implied = implied.map(|n| match n {
                    0 => "0",
                    2 => "2",
                    _ => "1",
                });
                best = Some((UNIT_NS[*unit], len, implied));
                best_chars = chars;
            }
        }
    }
    best
}

/// `text` at the start of `rest`, case folded: the matched byte
/// length in `rest`.
fn prefix_fold(rest: &str, text: &str) -> Option<usize> {
    let mut bytes = 0;
    let mut rc = rest.chars();
    for t in text.chars() {
        let r = rc.next()?;
        if r != t {
            // two ASCII characters fold by a bit, any other pair by
            // the tables
            let same = if r.is_ascii() && t.is_ascii() {
                r.eq_ignore_ascii_case(&t)
            } else {
                r.to_lowercase().eq(t.to_lowercase())
            };
            if !same {
                return None;
            }
        }
        bytes += r.len_utf8();
    }
    Some(bytes)
}

/// Parse span text (spec: The Durational Reading): an ISO-8601
/// duration (with a leading `-` accepted, so [`format_duration`]
/// output round-trips) or a systemd time-span. Returns
/// (secs, nanos) with nanos normalized into [0, 1e9).
/// Span text through a *unit table*: a magnitude glued to (or
/// spaced from) a unit expression the adapter's registry knows —
/// `5rep`, `0.4jaj`, `2fortnight` — reads as a span iff the unit's
/// base dimension is bare seconds. This is the durational
/// counterpart of quantity criteria paying custom units: the
/// builtin span grammar is consulted first by every caller, so
/// `min`/`h`/`d` keep their engine meaning, and a length like `5m`
/// resolves to meters (base `m`), fails the seconds check, and
/// refuses rather than comparing nonsense.
pub fn span_from_units(
    s: &str,
    scale: &dyn Fn(&str) -> Option<(f64, String)>,
) -> Option<(i64, u32)> {
    let s = s.trim();
    let split = s.find(|c: char| c.is_ascii_alphabetic())?;
    let (num, unit) = s.split_at(split);
    let num = num.trim();
    // A span's text opens with its magnitude (spec: The durational
    // coercion, "decimal components glued to unit names"): a unit's
    // name alone writes none, here as in the built-in span text. (A
    // missing magnitude was taken for one, so every text that named
    // a unit of time was a span: `= "a" * 2` was two years, `= "h" |
    // duration` an hour, and a column of one-letter codes or of the
    // words day and week answered spans under an operator. The
    // review of 2026-12-17, commands-stdlib B4; lang's reading of
    // 2026-12-18 for every site.)
    if num.is_empty() {
        return None;
    }
    let mag: f64 = num.parse().ok()?;
    let (factor, base) = scale(unit.trim())?;
    if base != "s" {
        return None;
    }
    let total = mag * factor;
    if !(total.is_finite() && (0.0..=i64::MAX as f64).contains(&total)) {
        return None;
    }
    let secs = total.floor() as i64;
    let nanos = ((total - total.floor()) * 1e9) as u32;
    Some((secs, nanos))
}

pub fn parse_span(s: &str) -> Option<(i64, u32)> {
    let s = s.trim();
    let (neg, body) = match s.strip_prefix('-') {
        Some(r) => (true, r.trim_start()),
        None => (false, s),
    };
    let total = if body.starts_with('P') || body.starts_with('p') {
        parse_iso_duration(body)?
    } else {
        if neg {
            return None; // the systemd form carries no sign
        }
        parse_systemd_span(body)?
    };
    let total = if neg { -total } else { total };
    let secs = i64::try_from(total.div_euclid(NS)).ok()?;
    let nanos = total.rem_euclid(NS) as u32;
    Some((secs, nanos))
}

/// The ISO-8601 week date: (week-numbering year, week). The week
/// containing the year's first Thursday is week 1.
pub fn iso_week(secs: i64) -> (i64, u32) {
    let days = secs.div_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    let doy = (days - days_from_civil(y, 1, 1) + 1) as i64; // 1-based
    let wd = weekday(secs) as i64; // 1 = Monday
    let week = (doy - wd + 10) / 7;
    let weeks_in = |year: i64| -> i64 {
        let jan1 = days_from_civil(year, 1, 1);
        let jan1_wd = ((jan1 + 3).rem_euclid(7)) + 1;
        let leap = days_from_civil(year + 1, 1, 1) - jan1 == 366;
        if jan1_wd == 4 || (leap && jan1_wd == 3) {
            53
        } else {
            52
        }
    };
    let _ = (m, d);
    if week < 1 {
        (y - 1, weeks_in(y - 1) as u32)
    } else if week > weeks_in(y) {
        (y + 1, 1)
    } else {
        (y, week as u32)
    }
}

/// `strftime`-style formatting (the C/POSIX standard Perl, Python,
/// and Ruby share), in the instant's own offset (UTC when none).
/// Supported: %Y %y %C %m %d %e %H %I %p %M %S %j %a %A %b %B %u %w
/// %V %G %g %F %T %R %D %s %z %Z %n %t %%, and glibc's `-` flag on
/// a numeric field for the value without padding (`%-d`, `%-m`,
/// `%-e`, `%-H`, `%-I`, `%-M`, `%-S`, `%-j`: `5 March 2024`,
/// `2:07 PM`). An unknown specifier passes through literally.
pub fn strftime(fmt: &str, secs: i64, nanos: u32, offset_min: Option<i16>) -> String {
    strftime_in(fmt, secs, nanos, offset_min, &crate::datenames::EN)
}

/// [`strftime`] writing a locale's month and weekday names for
/// `%B`, `%b`, `%A`, `%a` (`strftime(fmt; LOCALE)`): the form a
/// date takes (`6 октября`).
pub fn strftime_in(
    fmt: &str,
    secs: i64,
    nanos: u32,
    offset_min: Option<i16>,
    names: &crate::datenames::Names,
) -> String {
    // A month's form: the date form (`6 октября`) where the format
    // carries a day, the stand-alone (`октябрь 1899`) where it does
    // not, as the locale's data distinguishes them.
    let has_day = ["%d", "%e", "%-d", "%-e", "%F", "%D"]
        .iter()
        .any(|d| fmt.contains(d));
    strftime_form(fmt, secs, nanos, offset_min, names, has_day)
}

/// [`strftime_in`] with the month's form chosen by the caller:
/// `date_form` writes the form a date takes, otherwise the
/// stand-alone one.
pub fn strftime_form(
    fmt: &str,
    secs: i64,
    nanos: u32,
    offset_min: Option<i16>,
    names: &crate::datenames::Names,
    has_day: bool,
) -> String {
    strftime_cal_form(
        fmt,
        secs,
        nanos,
        offset_min,
        names,
        has_day,
        Default::default(),
        None,
    )
}

/// [`strftime_in`] with the date fields read in a calendar (spec:
/// Calendars): `%Y %m %d %e %j %B %b %F %D` mean that calendar's
/// fields and names, `%Y` the year in its era; `%EC` writes the era's
/// name, `%Ey` the year in the era, `%Er` the related Gregorian year
/// and `%EU` the cyclic year name of a lunisolar calendar. The names
/// come from `calnames` where given, else the Gregorian month names
/// by ordinal (the Julian calendar's).
pub fn strftime_cal(
    fmt: &str,
    secs: i64,
    nanos: u32,
    offset_min: Option<i16>,
    names: &crate::datenames::Names,
    calendar: crate::calendar::Calendar,
    calnames: Option<&crate::calnames::CalNames>,
) -> String {
    let has_day = ["%d", "%e", "%-d", "%-e", "%F", "%D"]
        .iter()
        .any(|d| fmt.contains(d));
    strftime_cal_form(
        fmt, secs, nanos, offset_min, names, has_day, calendar, calnames,
    )
}

/// The name of a month in a calendar's table: by its code, the
/// leap-year names first in a leap year, a derived leap-month name
/// where the calendar builds it from the base month's.
fn cal_month_name(
    cn: &crate::calnames::CalNames,
    date: &crate::calendar::CalendarDate,
    wide: bool,
) -> Option<String> {
    let pick = |row: &(&str, &str, &str)| if wide { row.1 } else { row.2 }.to_string();
    if date.leap_year
        && let Some(row) = cn.leap_year_months.iter().find(|(c, _, _)| *c == date.code)
    {
        return Some(pick(row));
    }
    if let Some(row) = cn.months.iter().find(|(c, _, _)| *c == date.code) {
        return Some(pick(row));
    }
    if date.leap_month()
        && let Some((pw, pa)) = cn.leap_pattern
        && let Some(base) = date.code.strip_suffix('L')
        && let Some(row) = cn.months.iter().find(|(c, _, _)| *c == base)
    {
        let pattern = if wide { pw } else { pa };
        return Some(pattern.replace("{0}", pick(row).as_str()));
    }
    None
}

/// The era's name in a calendar's table, the code itself where the
/// table has none; the Gregorian eras take the locale's names where
/// a table carries them.
fn era_name(
    cn: Option<&crate::calnames::CalNames>,
    names: &crate::datenames::Names,
    era: &str,
) -> String {
    if let Some(cn) = cn
        && let Some((_, n)) = cn.eras.iter().find(|(c, _)| *c == era)
    {
        return n.to_string();
    }
    let _ = names;
    match era {
        "ce" => "CE".to_string(),
        "bce" => "BCE".to_string(),
        other => other.to_string(),
    }
}

#[allow(clippy::too_many_arguments)]
fn strftime_cal_form(
    fmt: &str,
    secs: i64,
    nanos: u32,
    offset_min: Option<i16>,
    names: &crate::datenames::Names,
    has_day: bool,
    calendar: crate::calendar::Calendar,
    calnames: Option<&crate::calnames::CalNames>,
) -> String {
    strftime_cal_fields(
        fmt, secs, nanos, offset_min, names, has_day, calendar, calnames,
    )
    .into_iter()
    .map(|(_, text)| text)
    .collect()
}

/// What a piece of a formatted instant is, for a reader that sets a
/// column of instants field under field: a number, a name (a month,
/// a weekday, an era, a day period, a zone), or the pattern's own
/// characters between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Number,
    Name,
    Literal,
}

/// The pieces of a formatted instant as they are written, one for
/// each field of the pattern and one for each run of its own
/// characters.
#[derive(Default)]
struct Pieces(Vec<(FieldKind, String)>);

impl Pieces {
    fn add(&mut self, kind: FieldKind, text: &str) {
        match self.0.last_mut() {
            Some((FieldKind::Literal, held)) if kind == FieldKind::Literal => held.push_str(text),
            _ if kind == FieldKind::Literal && text.is_empty() => {}
            _ => self.0.push((kind, text.to_string())),
        }
    }
    /// The pattern's own character.
    fn push(&mut self, c: char) {
        self.add(FieldKind::Literal, c.encode_utf8(&mut [0; 4]));
    }
    /// The pattern's own characters.
    fn push_str(&mut self, text: &str) {
        self.add(FieldKind::Literal, text);
    }
    fn number(&mut self, text: &str) {
        self.add(FieldKind::Number, text);
    }
    fn name(&mut self, text: &str) {
        self.add(FieldKind::Name, text);
    }
}

/// [`strftime_form`] by its pieces: the same text, a field a piece.
/// A grid that draws a column of instants under a locale pads each
/// field to the column's widest (the user's ruling of 2026-12-24:
/// "date alignment"), which wants the fields and not the one text.
pub fn strftime_fields_form(
    fmt: &str,
    secs: i64,
    nanos: u32,
    offset_min: Option<i16>,
    names: &crate::datenames::Names,
    has_day: bool,
) -> Vec<(FieldKind, String)> {
    strftime_cal_fields(
        fmt,
        secs,
        nanos,
        offset_min,
        names,
        has_day,
        Default::default(),
        None,
    )
}

/// [`strftime_cal`] by its pieces.
pub fn strftime_fields_cal(
    fmt: &str,
    secs: i64,
    nanos: u32,
    offset_min: Option<i16>,
    names: &crate::datenames::Names,
    calendar: crate::calendar::Calendar,
    calnames: Option<&crate::calnames::CalNames>,
) -> Vec<(FieldKind, String)> {
    let has_day = ["%d", "%e", "%-d", "%-e", "%F", "%D"]
        .iter()
        .any(|d| fmt.contains(d));
    strftime_cal_fields(
        fmt, secs, nanos, offset_min, names, has_day, calendar, calnames,
    )
}

#[allow(clippy::too_many_arguments)]
fn strftime_cal_fields(
    fmt: &str,
    secs: i64,
    nanos: u32,
    offset_min: Option<i16>,
    names: &crate::datenames::Names,
    has_day: bool,
    calendar: crate::calendar::Calendar,
    calnames: Option<&crate::calnames::CalNames>,
) -> Vec<(FieldKind, String)> {
    let _ = nanos;
    let month_form = |forms: &'static [&'static str]| {
        if has_day {
            forms[0]
        } else {
            forms.get(1).copied().unwrap_or(forms[0])
        }
    };
    let local = secs.saturating_add(offset_min.unwrap_or(0) as i64 * 60);
    let (gy0, gmo, gd, h, mi, se) = components(local);
    let wd = weekday(local); // 1 = Monday
    let (gy, gw) = iso_week(local);
    // The date fields: the calendar's where one is read, else the
    // Gregorian ones.
    let cal_date = (calendar != Default::default())
        .then(|| crate::calendar::date(calendar, local.div_euclid(86400)))
        .flatten();
    let (y, mo, d, doy) = match &cal_date {
        Some(cd) => (
            cd.year,
            u32::from(cd.month),
            u32::from(cd.day),
            i64::from(cd.day_of_year),
        ),
        None => (
            gy0,
            gmo,
            gd,
            local.div_euclid(86400) - days_from_civil(gy0, 1, 1) + 1,
        ),
    };
    let month_name = |wide: bool| -> String {
        if let Some(cd) = &cal_date
            && let Some(cn) = calnames
            && let Some(n) = cal_month_name(cn, cd, wide)
        {
            return n;
        }
        let table = if wide {
            &names.months
        } else {
            &names.months_abbr
        };
        match table.get((mo as usize).wrapping_sub(1)) {
            Some(forms) => month_form(forms).to_string(),
            None => mo.to_string(),
        }
    };
    let mut out = Pieces::default();
    let mut chars = fmt.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        // glibc's `-` flag: the numeric field without padding; its
        // `E` flag: the era forms (%EC the era name, %Ey the year in
        // the era) and, here, %Er and %EU for the lunisolar calendars.
        let (spec, bare, era) = match chars.next() {
            Some('-') => (chars.next(), true, false),
            Some('E') => (chars.next(), false, true),
            other => (other, false, false),
        };
        if era {
            match spec {
                Some('C') => {
                    let code = cal_date
                        .as_ref()
                        .and_then(|cd| cd.era.clone())
                        .unwrap_or_else(|| if gy0 > 0 { "ce".into() } else { "bce".into() });
                    out.name(&era_name(calnames, names, &code));
                }
                Some('y') => out.number(&y.to_string()),
                Some('r') => out.number(
                    &cal_date
                        .as_ref()
                        .map_or(gy0, |cd| cd.related_iso)
                        .to_string(),
                ),
                Some('U') => {
                    let cyclic = cal_date.as_ref().and_then(|cd| cd.cyclic_year);
                    match (cyclic, calnames) {
                        (Some(n), Some(cn))
                            if (1..=60).contains(&n) && cn.cyclic_years.len() == 60 =>
                        {
                            out.name(cn.cyclic_years[usize::from(n) - 1])
                        }
                        (Some(n), _) => out.number(&n.to_string()),
                        (None, _) => out.number(&y.to_string()),
                    }
                }
                Some(other) => {
                    out.push_str("%E");
                    out.push(other);
                }
                None => out.push_str("%E"),
            }
            continue;
        }
        let field = |value: i64, width: usize| {
            if bare {
                value.to_string()
            } else {
                format!("{value:0width$}")
            }
        };
        match spec {
            // the Gregorian year zero-padded to four digits as C has
            // it; a calendar's year in its era as the calendar counts
            // it (Reiwa 6, not 0006)
            Some('Y') if cal_date.is_some() => out.number(&y.to_string()),
            Some('Y') => out.number(&format!("{y:04}")),
            Some('y') => out.number(&format!("{:02}", y.rem_euclid(100))),
            Some('C') => out.number(&format!("{:02}", y.div_euclid(100))),
            Some('m') => out.number(&field(mo as i64, 2)),
            Some('d') => out.number(&field(d as i64, 2)),
            Some('e') if bare => out.number(&d.to_string()),
            Some('e') => out.number(&format!("{d:2}")),
            Some('H') => out.number(&field(h as i64, 2)),
            Some('I') => {
                let h12 = if h % 12 == 0 { 12 } else { h % 12 };
                out.number(&field(h12 as i64, 2));
            }
            Some('p') => out.name(names.periods[usize::from(h >= 12)][0]),
            Some('M') => out.number(&field(mi as i64, 2)),
            Some('S') => out.number(&field(se as i64, 2)),
            Some('j') => out.number(&field(doy, 3)),
            Some('a') => out.name(names.days_abbr[(wd - 1) as usize][0]),
            Some('A') => out.name(names.days[(wd - 1) as usize][0]),
            Some('b') => out.name(&month_name(false)),
            Some('B') => out.name(&month_name(true)),
            Some('u') => out.number(&wd.to_string()),
            Some('w') => out.number(&(wd % 7).to_string()),
            Some('V') => out.number(&format!("{gw:02}")),
            Some('G') => out.number(&format!("{gy:04}")),
            Some('g') => out.number(&format!("{:02}", gy.rem_euclid(100))),
            Some('F') => out.number(&format!("{y:04}-{mo:02}-{d:02}")),
            Some('T') => out.number(&format!("{h:02}:{mi:02}:{se:02}")),
            Some('R') => out.number(&format!("{h:02}:{mi:02}")),
            Some('D') => out.number(&format!("{mo:02}/{d:02}/{:02}", y.rem_euclid(100))),
            Some('s') => out.number(&secs.to_string()),
            Some('z') => {
                let m = offset_min.unwrap_or(0);
                let sign = if m < 0 { '-' } else { '+' };
                let m = m.unsigned_abs();
                out.number(&format!("{sign}{:02}{:02}", m / 60, m % 60));
            }
            Some('Z') => out.name(match offset_min {
                None | Some(0) => "UTC",
                _ => "",
            }),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('%') => out.push('%'),
            Some(other) => {
                out.push('%');
                if bare {
                    out.push('-');
                }
                out.push(other);
            }
            None => out.push_str(if bare { "%-" } else { "%" }),
        }
    }
    out.0
}

/// `strptime`-style parsing — [`strftime`]'s inverse, sharing its
/// C/POSIX specifier standard and fixed English names (no locale
/// is read). Fields the format does not carry default to the Unix
/// epoch's (1970-01-01T00:00:00); a parsed `%z` offset is kept for
/// display and a format without one reads as UTC; the entire input
/// must match. Parsing specifiers: %Y %y %C %m %d %e %H %I %p %M
/// %S %a %A %b %B %F %T %R %D %s %z %n %t %%; whitespace in the
/// format matches a run of input whitespace.
pub fn strptime(input: &str, fmt: &str) -> Option<(i64, u32, Option<i16>)> {
    strptime_in(input, fmt, &crate::datenames::EN)
}

/// [`strptime`] reading a locale's month and weekday names for
/// `%B`, `%b`, `%A`, `%a` (`strptime(fmt; LOCALE)`): every form
/// the locale's table lists parses (`октября` in a date,
/// `октябрь` alone), case folded, the longest spelling first.
/// Format literals match as written, so `'%d %B %Y г.'` reads
/// `6 октября 1899 г.`.
pub fn strptime_in(
    input: &str,
    fmt: &str,
    names: &crate::datenames::Names,
) -> Option<(i64, u32, Option<i16>)> {
    strptime_cal(input, fmt, names, Default::default(), None)
}

/// [`strptime_in`] with the date fields read in a calendar (spec:
/// Calendars): `%Y` is the year in the calendar's current era unless
/// `%EC` names one, `%m` the month's ordinal, `%B %b` its name in
/// the calendar's table (a leap month's name reads as that month),
/// `%d` the day. Padded and unpadded fields read alike.
pub fn strptime_cal(
    input: &str,
    fmt: &str,
    names: &crate::datenames::Names,
    calendar: crate::calendar::Calendar,
    calnames: Option<&crate::calnames::CalNames>,
) -> Option<(i64, u32, Option<i16>)> {
    let inb = input.as_bytes();
    let mut i = 0usize; // input cursor
    let (mut year, mut mo, mut d) = (1970i64, 1u32, 1u32);
    let in_calendar = calendar != Default::default();
    let mut era: Option<String> = None;
    let mut month_code: Option<String> = None;
    let (mut h, mut mi, mut se) = (0u32, 0u32, 0u32);
    let mut century: Option<i64> = None;
    let mut h12: Option<u32> = None;
    let mut pm: Option<bool> = None;
    let mut offset: Option<i16> = None;
    let mut epoch_direct: Option<i64> = None;

    // Parse 1..=max digits (a leading space tolerated when `pad`).
    fn digits(b: &[u8], i: &mut usize, max: usize, pad: bool) -> Option<i64> {
        if pad && *i < b.len() && b[*i] == b' ' {
            *i += 1;
        }
        let start = *i;
        while *i < b.len() && *i - start < max && b[*i].is_ascii_digit() {
            *i += 1;
        }
        if *i == start {
            return None;
        }
        std::str::from_utf8(&b[start..*i]).ok()?.parse().ok()
    }
    let mut chars = fmt.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_whitespace() {
            // Format whitespace matches a run of input whitespace.
            while i < inb.len() && (inb[i] as char).is_whitespace() {
                i += 1;
            }
            continue;
        }
        if c != '%' {
            // A format literal matches its own (possibly multibyte)
            // char, not a single input byte reinterpreted as a char.
            // `i` is always kept on a char boundary, so this slice is
            // safe.
            if input[i..].starts_with(c) {
                i += c.len_utf8();
                continue;
            }
            return None;
        }
        // glibc's `-` flag asks for no padding when writing; reading
        // takes a padded and an unpadded field alike, so the flag is
        // accepted and makes no difference. The `E` flag reads the
        // era forms: %EC an era name, %Ey the year in the era.
        let (spec, era_flag) = match chars.next() {
            Some('-') => (chars.next(), false),
            Some('E') => (chars.next(), true),
            other => (other, false),
        };
        if era_flag {
            match spec {
                Some('C') => {
                    // the era names of the calendar's table, the
                    // Gregorian CE/BCE besides
                    let mut rows: Vec<(String, Vec<&str>)> = Vec::new();
                    if let Some(cn) = calnames {
                        for (code, name) in cn.eras {
                            rows.push((code.to_string(), vec![name]));
                        }
                    }
                    rows.push(("ce".into(), vec!["CE", "AD"]));
                    rows.push(("bce".into(), vec!["BCE", "BC"]));
                    let entries: Vec<&[&str]> = rows.iter().map(|(_, v)| v.as_slice()).collect();
                    let (k, len) = crate::datenames::match_name(&input[i..], &entries)?;
                    i += len;
                    era = Some(rows[k].0.clone());
                }
                Some('y') => year = digits(inb, &mut i, 6, false)?,
                _ => return None,
            }
            continue;
        }
        match spec {
            Some('Y') => year = digits(inb, &mut i, 6, false)?,
            Some('y') => {
                let v = digits(inb, &mut i, 2, false)?;
                year = if v >= 69 { 1900 + v } else { 2000 + v };
            }
            Some('C') => century = Some(digits(inb, &mut i, 2, false)?),
            Some('m') => mo = digits(inb, &mut i, 2, false)? as u32,
            Some('d') => d = digits(inb, &mut i, 2, false)? as u32,
            Some('e') => d = digits(inb, &mut i, 2, true)? as u32,
            Some('H') => h = digits(inb, &mut i, 2, false)? as u32,
            Some('I') => h12 = Some(digits(inb, &mut i, 2, false)? as u32),
            Some('p') => {
                // the locale's day periods, the Latin AM/PM besides
                let am: Vec<&str> = names.periods[0].iter().copied().chain(["AM"]).collect();
                let pm_names: Vec<&str> = names.periods[1].iter().copied().chain(["PM"]).collect();
                let (k, len) = crate::datenames::match_name(
                    &input[i..],
                    &[am.as_slice(), pm_names.as_slice()],
                )?;
                i += len;
                pm = Some(k == 1);
            }
            Some('M') => mi = digits(inb, &mut i, 2, false)? as u32,
            Some('S') => se = digits(inb, &mut i, 2, false)? as u32,
            Some('a') | Some('A') => {
                // Parsed and discarded: the date fields decide.
                let (_, len) = crate::datenames::match_name(&input[i..], &names.days)
                    .or_else(|| crate::datenames::match_name(&input[i..], &names.days_abbr))?;
                i += len;
            }
            Some('b') | Some('B') if in_calendar && calnames.is_some() => {
                // the calendar's month names, by code: every row's
                // wide and abbreviated forms, the leap-year names,
                // and the derived leap-month names
                let cn = calnames.expect("checked");
                let mut rows: Vec<(String, Vec<String>)> = Vec::new();
                for (code, wide, abbr) in cn.months {
                    rows.push((code.to_string(), vec![wide.to_string(), abbr.to_string()]));
                    if let Some((pw, pa)) = cn.leap_pattern
                        && let Some(n) = code.strip_prefix('M')
                        && !code.ends_with('L')
                    {
                        rows.push((
                            format!("M{n}L"),
                            vec![pw.replace("{0}", wide), pa.replace("{0}", abbr)],
                        ));
                    }
                }
                for (code, wide, abbr) in cn.leap_year_months {
                    rows.push((code.to_string(), vec![wide.to_string(), abbr.to_string()]));
                }
                let owned: Vec<Vec<&str>> = rows
                    .iter()
                    .map(|(_, v)| v.iter().map(String::as_str).collect())
                    .collect();
                let entries: Vec<&[&str]> = owned.iter().map(Vec::as_slice).collect();
                let (k, len) = crate::datenames::match_name(&input[i..], &entries)?;
                i += len;
                month_code = Some(rows[k].0.clone());
            }
            Some('b') | Some('B') => {
                let (k, len) = crate::datenames::match_name(&input[i..], &names.months)
                    .or_else(|| crate::datenames::match_name(&input[i..], &names.months_abbr))?;
                i += len;
                mo = k as u32 + 1;
            }
            Some('F') => {
                year = digits(inb, &mut i, 4, false)?;
                if i >= inb.len() || inb[i] != b'-' {
                    return None;
                }
                i += 1;
                mo = digits(inb, &mut i, 2, false)? as u32;
                if i >= inb.len() || inb[i] != b'-' {
                    return None;
                }
                i += 1;
                d = digits(inb, &mut i, 2, false)? as u32;
            }
            Some(sp @ ('T' | 'R')) => {
                h = digits(inb, &mut i, 2, false)? as u32;
                if i >= inb.len() || inb[i] != b':' {
                    return None;
                }
                i += 1;
                mi = digits(inb, &mut i, 2, false)? as u32;
                // %T carries seconds; %R stops at minutes.
                if sp == 'T' {
                    if i >= inb.len() || inb[i] != b':' {
                        return None;
                    }
                    i += 1;
                    se = digits(inb, &mut i, 2, false)? as u32;
                }
            }
            Some('D') => {
                mo = digits(inb, &mut i, 2, false)? as u32;
                if i >= inb.len() || inb[i] != b'/' {
                    return None;
                }
                i += 1;
                d = digits(inb, &mut i, 2, false)? as u32;
                if i >= inb.len() || inb[i] != b'/' {
                    return None;
                }
                i += 1;
                let v = digits(inb, &mut i, 2, false)?;
                year = if v >= 69 { 1900 + v } else { 2000 + v };
            }
            Some('s') => {
                let neg = i < inb.len() && inb[i] == b'-';
                if neg {
                    i += 1;
                }
                let v = digits(inb, &mut i, 19, false)?;
                epoch_direct = Some(if neg { -v } else { v });
            }
            Some('z') => {
                if i < inb.len() && (inb[i] == b'Z' || inb[i] == b'z') {
                    i += 1;
                    offset = Some(0);
                } else {
                    let sign = match inb.get(i) {
                        Some(b'+') => 1i32,
                        Some(b'-') => -1i32,
                        _ => return None,
                    };
                    i += 1;
                    let oh = digits(inb, &mut i, 2, false)? as i32;
                    if i < inb.len() && inb[i] == b':' {
                        i += 1;
                    }
                    let om = digits(inb, &mut i, 2, false)? as i32;
                    if oh > 23 || om > 59 {
                        return None;
                    }
                    offset = Some((sign * (oh * 60 + om)) as i16);
                }
            }
            Some('n') | Some('t') => {
                while i < inb.len() && (inb[i] as char).is_whitespace() {
                    i += 1;
                }
            }
            Some('%') => {
                if i < inb.len() && inb[i] == b'%' {
                    i += 1;
                } else {
                    return None;
                }
            }
            _ => return None, // unknown specifier: no parse
        }
    }
    // Trailing input beyond the format is a non-match.
    while i < inb.len() && (inb[i] as char).is_whitespace() {
        i += 1;
    }
    if i != inb.len() {
        return None;
    }

    if let Some(secs) = epoch_direct {
        // Bound %s to the civil years 0000-9999 (what the other
        // mint routes' four-digit years already imply): an epoch
        // near i64::MAX would overflow display-offset arithmetic,
        // and a nineteen-digit "timestamp" is junk, not a reading.
        if !(-62_167_219_200..=253_402_300_799).contains(&secs) {
            return None;
        }
        return Some((secs, 0, offset));
    }
    if let Some(c) = century {
        year = c * 100 + year.rem_euclid(100);
    }
    if let Some(hh) = h12 {
        if !(1..=12).contains(&hh) {
            return None;
        }
        h = match pm {
            Some(true) => hh % 12 + 12,
            Some(false) => hh % 12,
            None => hh,
        };
    }
    if in_calendar {
        // the calendar's own fields to a day of the timeline
        if h > 23 || mi > 59 || se > 60 || d == 0 || d > 31 {
            return None;
        }
        let day = u8::try_from(d).ok()?;
        let days = match &month_code {
            Some(code) => {
                crate::calendar::days_from_code(calendar, era.as_deref(), year, code, day)?
            }
            None => crate::calendar::days_from_ordinal(
                calendar,
                era.as_deref(),
                year,
                u8::try_from(mo).ok()?,
                day,
            )?,
        };
        let mut secs = days * 86400 + h as i64 * 3600 + mi as i64 * 60 + se as i64;
        if let Some(m) = offset {
            secs -= m as i64 * 60;
        }
        return Some((secs, 0, offset));
    }
    if let Some(code) = &month_code {
        mo = code
            .trim_start_matches('M')
            .trim_end_matches('L')
            .parse()
            .ok()?;
    }
    if let Some(e) = &era
        && e == "bce"
    {
        year = 1 - year;
    }
    if !(1..=12).contains(&mo)
        || d < 1
        || d > days_in_month(year, mo)
        || h > 23
        || mi > 59
        || se > 60
    {
        return None;
    }
    let mut secs =
        days_from_civil(year, mo, d) * 86400 + h as i64 * 3600 + mi as i64 * 60 + se as i64;
    if let Some(m) = offset {
        secs -= m as i64 * 60;
    }
    Some((secs, 0, offset))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_takes_digits_only() {
        assert!(parse_iso("2024-02-15").is_some());
        for bad in [
            "2024-+1-+5",
            "2024-02-1 ",
            "+024-02-15",
            "2024-02-15T+1:05",
            "2024-02-15T10:+5",
            "2024-02-15T10:05:+1",
            "2024-02-15T10:05+-100",
        ] {
            assert!(parse_iso(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn civil_round_trip() {
        for &(y, m, d) in &[(1970, 1, 1), (2024, 2, 29), (1969, 12, 31), (2026, 7, 11)] {
            let days = days_from_civil(y, m, d);
            assert_eq!(civil_from_days(days), (y, m, d));
        }
        assert_eq!(days_from_civil(1970, 1, 1), 0);
    }

    #[test]
    fn iso_parse_and_format() {
        assert_eq!(parse_iso("2024-02-15"), Some((1707955200, 0, None)));
        assert_eq!(
            parse_iso("2024-02-15T13:26:40Z"),
            Some((1708003600, 0, Some(0)))
        );
        assert_eq!(
            parse_iso("2024-02-15T14:26:40+01:00"),
            Some((1708003600, 0, Some(60)))
        );
        assert_eq!(format_instant(1707955200, 0, None), "2024-02-15");
        assert_eq!(
            format_instant(1708003600, 0, Some(0)),
            "2024-02-15T13:26:40Z"
        );
        assert_eq!(
            format_instant(1708003600, 0, Some(60)),
            "2024-02-15T14:26:40+01:00"
        );
        assert_eq!(parse_iso("not a date"), None);
    }

    #[test]
    fn iso_compact_parse_and_format() {
        // The compact form agrees with the dashed form on the timeline.
        assert_eq!(
            parse_iso_compact("20240215T132640Z"),
            parse_iso("2024-02-15T13:26:40Z")
        );
        // Leap day passes the same civil validation as the dashed form.
        let (leap, _, _) = parse_iso("2024-02-29").unwrap();
        assert_eq!(
            parse_iso_compact("20240229T000000Z"),
            Some((leap, 0, Some(0)))
        );
        // Shape violations: wrong length, separators, lowercase z,
        // bad month/day, out-of-range time.
        for bad in [
            "2024-02-15T13:26:40Z",
            "20240215T132640",
            "20240215t132640Z",
            "20240215T132640z",
            "20241315T132640Z",
            "20230229T000000Z",
            "20240215T246060Z",
            "20240215 132640Z",
        ] {
            assert_eq!(parse_iso_compact(bad), None, "{bad}");
        }
        // parse_iso itself still rejects the compact spelling.
        assert_eq!(parse_iso("20240215T132640Z"), None);
        // The compact form parses to the same instant the dashed
        // one formats to; nothing emits the compact form any more.
        let (secs, _, _) = parse_iso_compact("20240215T132640Z").unwrap();
        assert_eq!(format_instant(secs, 0, Some(0)), "2024-02-15T13:26:40Z");
    }

    #[test]
    fn durations() {
        assert_eq!(format_duration(0, 0), "PT0S");
        assert_eq!(format_duration(86400 + 3661, 0), "P1DT1H1M1S");
        assert_eq!(format_duration(-90, 0), "-PT1M30S");
        assert_eq!(format_duration(2592000, 0), "P30D");
    }

    #[test]
    fn iso_weeks() {
        // 2024-01-01 is a Monday: week 1 of 2024.
        let (s, _, _) = parse_iso("2024-01-01").unwrap();
        assert_eq!(iso_week(s), (2024, 1));
        // 2023-01-01 is a Sunday: it belongs to 2022-W52.
        let (s, _, _) = parse_iso("2023-01-01").unwrap();
        assert_eq!(iso_week(s), (2022, 52));
        // 2020-12-31 falls in 2020-W53 (a 53-week year).
        let (s, _, _) = parse_iso("2020-12-31").unwrap();
        assert_eq!(iso_week(s), (2020, 53));
    }

    #[test]
    fn strftime_specifiers() {
        let (s, n, o) = parse_iso("2024-02-15T13:26:40Z").unwrap();
        assert_eq!(
            strftime("%Y-%m-%d %H:%M:%S", s, n, o),
            "2024-02-15 13:26:40"
        );
        assert_eq!(
            strftime("%A, %B %e (%a %b)", s, n, o),
            "Thursday, February 15 (Thu Feb)"
        );
        assert_eq!(strftime("%G-w%V day %u", s, n, o), "2024-w07 day 4");
        assert_eq!(strftime("%I:%M %p %z %Z", s, n, o), "01:26 PM +0000 UTC");
        // glibc's `-` flag: no padding
        assert_eq!(strftime("%-I:%M %p", s, n, o), "1:26 PM");
        let (s5, n5, o5) = parse_iso("2024-03-05T09:05:07Z").unwrap();
        assert_eq!(
            strftime("%-d %B %Y %-H:%M:%S", s5, n5, o5),
            "5 March 2024 9:05:07"
        );
        assert_eq!(
            strftime("%-m/%-d/%y %-M %-S %-j", s5, n5, o5),
            "3/5/24 5 7 65"
        );
        assert_eq!(strftime("%-e|%e|%d", s5, n5, o5), "5| 5|05");
        assert_eq!(strftime("%-q", s5, n5, o5), "%-q");
        // reading takes padded and unpadded alike, flag or no flag
        assert_eq!(
            strptime("5 March 2024", "%-d %B %Y"),
            strptime("05 March 2024", "%d %B %Y")
        );
        assert_eq!(
            strptime("9:05:07", "%-H:%M:%S"),
            strptime("09:05:07", "%H:%M:%S")
        );
        // the locale's day periods
        let ar = crate::datenames::names("ar").unwrap();
        assert_eq!(strftime_in("%-I:%M %p", s, n, o, ar), "1:26 م");
        assert_eq!(
            strptime_in("1:26 م", "%-I:%M %p", ar),
            strptime("1:26 PM", "%I:%M %p")
        );
        assert_eq!(
            strptime_in("1:26 PM", "%I:%M %p", ar),
            strptime("1:26 PM", "%I:%M %p")
        );
        let es = crate::datenames::names("es").unwrap();
        assert_eq!(strftime_in("%-I:%M %p", s, n, o, es), "1:26 p. m.");
        // a region's names: en-AU abbreviates June and July in full,
        // writes am/pm, and still reads the language's spellings
        let au = crate::datenames::names("en-AU").unwrap();
        let (sj, nj, oj) = parse_iso("2024-06-05T13:26:40Z").unwrap();
        assert_eq!(
            strftime_in("%-d %b %Y %-I:%M %p", sj, nj, oj, au),
            "5 June 2024 1:26 pm"
        );
        assert_eq!(
            strptime_in("5 Jun 2024", "%d %b %Y", au),
            strptime("5 Jun 2024", "%d %b %Y")
        );
        assert_eq!(
            strptime_in("5 June 2024", "%d %b %Y", au),
            strptime("5 Jun 2024", "%d %b %Y")
        );
        let gb = crate::datenames::names("en-GB").unwrap();
        assert_eq!(strftime_in("%b %p", s5, n5, o5, gb), "Mar am");
        assert_eq!(
            strftime_in("%b", parse_iso("2024-09-05").unwrap().0, 0, None, gb),
            "Sept"
        );
        assert!(crate::datenames::names("en-US").is_some());
        assert_eq!(crate::regional::locale_id("en_gb"), "en-GB");
        assert_eq!(crate::regional::locale_id("EN-GB.UTF-8"), "en-GB");
        assert_eq!(crate::regional::locale_id("zh-TW"), "zh-Hant");
        assert_eq!(crate::regional::locale_id("zh_Hant_TW"), "zh-Hant");
        assert_eq!(crate::regional::locale_id("zh-HK"), "zh-Hant-HK");
        assert_eq!(crate::regional::locale_id("zh-CN"), "zh");
        assert_eq!(crate::regional::locale_id("ru_RU.UTF-8@petr1708"), "ru-RU");
        assert_eq!(crate::regional::locale_id("es-419"), "es-419");
        assert!(crate::regional::regional("en-US").is_none());
        assert!(crate::regional::regional("ru-RU").is_none());
        assert_eq!(
            crate::regional::regional("en-GB").unwrap().instant,
            "%-d %b %Y, %H:%M:%S"
        );
        assert_eq!(
            crate::regional::regional("fr-CA").unwrap().instant,
            "%-d %b %Y, %H h %M min %S s"
        );
        assert_eq!(
            crate::regional::regional("zh-Hant-TW").unwrap().tag,
            "zh-Hant"
        );
        assert_eq!(
            crate::regional::regional("zh-MO").unwrap().tag,
            "zh-Hant-MO"
        );
        assert_eq!(crate::regional::regional("de-CH").unwrap().group, "'");
        assert_eq!(crate::regional::regional("de-CH").unwrap().decimal, '.');
        assert!(
            crate::regional::REGIONAL
                .windows(2)
                .all(|w| w[0].tag < w[1].tag)
        );
        assert_eq!(
            strptime_in("1:26 p.m.", "%I:%M %p", es),
            strptime("1:26 PM", "%I:%M %p")
        );
        assert_eq!(strftime("100%% %q", s, n, o), "100% %q");
        let (s, n, o) = parse_iso("2024-02-15T14:26:40+01:00").unwrap();
        assert_eq!(strftime("%T %z", s, n, o), "14:26:40 +0100");
    }

    #[test]
    fn span_from_unit_table() {
        // A stand-in registry: the Klingon hour and day, and a
        // length unit that must NOT read as a span.
        let scale = |u: &str| -> Option<(f64, String)> {
            match u {
                "rep" => Some((4500.0, "s".into())),
                "jaj" => Some((108000.0, "s".into())),
                "kellicam" => Some((2000.0, "m".into())),
                _ => None,
            }
        };
        assert_eq!(span_from_units("5rep", &scale), Some((22500, 0)));
        assert_eq!(span_from_units("0.5jaj", &scale), Some((54000, 0)));
        // a unit's name alone writes no span
        assert_eq!(span_from_units("jaj", &scale), None);
        assert_eq!(span_from_units("1jaj", &scale), Some((108000, 0)));
        // Wrong dimension refuses; unknown unit refuses.
        assert_eq!(span_from_units("3kellicam", &scale), None);
        assert_eq!(span_from_units("3glorp", &scale), None);
        // Negative spans refuse, like builtin span text.
        assert_eq!(span_from_units("-1rep", &scale), None);
    }

    #[test]
    fn span_parsing() {
        // systemd form: glued, spaced, fractional, any order.
        assert_eq!(parse_span("12h"), Some((43200, 0)));
        assert_eq!(parse_span("5d3h5min"), Some((443100, 0)));
        assert_eq!(parse_span("5d 3h 5min"), Some((443100, 0)));
        assert_eq!(parse_span("1.5h"), Some((5400, 0)));
        assert_eq!(parse_span("5min3h5d"), Some((443100, 0)));
        assert_eq!(parse_span("2w"), Some((1209600, 0)));
        assert_eq!(parse_span("250ms"), Some((0, 250_000_000)));
        assert_eq!(parse_span("1s500ms"), Some((1, 500_000_000)));
        // The GOST Cyrillic designations read always: the mixed form
        // a Russian locale prints reads back, glued or spaced.
        assert_eq!(parse_span("1ч 30мин"), Some((5400, 0)));
        assert_eq!(parse_span("1ч30мин"), Some((5400, 0)));
        assert_eq!(parse_span("1 ч 30 мин"), Some((5400, 0)));
        assert_eq!(parse_span("5сут 3ч 5мин"), Some((443100, 0)));
        assert_eq!(parse_span("1с 500мс"), Some((1, 500_000_000)));
        assert_eq!(parse_span("2мкс"), Some((0, 2_000)));
        assert_eq!(parse_span("1м"), None);
        // Every locale's designations read, glued or spaced, dotted
        // or worded; a number-less Arabic form carries its count.
        for text in [
            "5 j 3 h 5 min",
            "5 Tg. 3 Std. 5 Min.",
            "5 Tg.3 Std.5 Min.",
            "5天3小时5分钟",
            "5 日 3 時間 5 分",
            "5 gün 3 sa. 5 dk.",
            "5 dias 3 h 5 min",
            "5 giorni 3 h 5 min",
            "5 أيام 3 س 5 د",
            "5 сут 3 ч 5 мин",
            "5\u{a0}j 3\u{202f}h 5 min",
        ] {
            assert_eq!(parse_span(text), Some((443100, 0)), "{text}");
        }
        assert_eq!(parse_span("يوم"), Some((86400, 0)));
        assert_eq!(parse_span("يومان 3 س"), Some((183600, 0)));
        assert_eq!(parse_span("1 giorno"), Some((86400, 0)));
        assert_eq!(parse_span("500 ملي ث"), Some((0, 500_000_000)));
        assert_eq!(parse_span("2 μs"), Some((0, 2_000)));
        assert_eq!(parse_span("5 sa"), None);
        // ISO-8601 form, round-tripping format_duration.
        assert_eq!(parse_span("P5DT3H5M"), Some((443100, 0)));
        assert_eq!(parse_span("PT0S"), Some((0, 0)));
        assert_eq!(parse_span("P2W"), Some((1209600, 0)));
        assert_eq!(parse_span("PT0.5S"), Some((0, 500_000_000)));
        assert_eq!(parse_span("-PT1M30S"), Some((-90, 0)));
        for secs in [0i64, 90, 443100, 2592000] {
            let text = format_duration(secs, 0);
            assert_eq!(parse_span(&text), Some((secs, 0)), "{text}");
        }
        // No default unit, no months/years, no sign on spans.
        assert_eq!(parse_span("300"), None);
        assert_eq!(parse_span("5M"), None);
        assert_eq!(parse_span("1y"), None);
        assert_eq!(parse_span("P1M"), None);
        assert_eq!(parse_span("P1Y"), None);
        assert_eq!(parse_span("-5d"), None);
        assert_eq!(parse_span(""), None);
        assert_eq!(parse_span("hello"), None);
    }

    /// A text that opens with no unit's first character is turned
    /// away before the spellings are tried; every spelling any locale
    /// writes still reads, in its own case and folded.
    #[test]
    fn every_designation_still_reads() {
        let designations = crate::durnames::designations();
        assert!(designations.len() > 40, "{}", designations.len());
        for (text, _, implied) in designations {
            let written = match implied {
                Some(_) => text.clone(),
                None => format!("3 {text}"),
            };
            assert!(parse_span(&written).is_some(), "{written}");
            // folded the other way, where the fold is one to one
            let upper = text.to_uppercase();
            if upper.chars().count() == text.chars().count()
                && upper.to_lowercase() == text.to_lowercase()
            {
                let written = match implied {
                    Some(_) => upper.clone(),
                    None => format!("3 {upper}"),
                };
                assert_eq!(
                    parse_span(&written).is_some(),
                    true,
                    "{written} (the upper case of {text})"
                );
            }
        }
        for latin in [
            "3 NS",
            "3 Sec",
            "3 MINUTES",
            "3 Hr",
            "3 D",
            "3 Weeks",
            "3 MS",
        ] {
            assert!(parse_span(latin).is_some(), "{latin}");
        }
        // what opens no unit: a path, a name, the rest of an ISO date
        for text in [
            "/search",
            "#tag",
            "2026-07-03T08:53:18Z",
            "3 /h",
            "3 _d",
            "3",
            "3 ",
        ] {
            assert_eq!(parse_span(text), None, "{text}");
        }
        // a first character that opens a unit and a text that is none
        for text in ["search", "3 search", "3 hello", "3 dx", "день"] {
            assert_eq!(parse_span(text), None, "{text}");
        }
        // a unit with no number before it is no span (it is told so
        // before the table is walked), but for the designation that
        // carries its own count
        for text in ["week", "w123", "min", "hours", "h2"] {
            assert_eq!(parse_span(text), None, "{text}");
        }
        assert_eq!(parse_span("يوم"), Some((86400, 0)));
    }

    #[test]
    fn strptime_specifiers() {
        // The prime pair: strptime inverts strftime.
        let (s, n, o) = parse_iso("2024-02-15T13:26:40Z").unwrap();
        for fmt in ["%Y-%m-%d %H:%M:%S", "%F %T", "%d/%m/%Y %H:%M:%S"] {
            let text = strftime(fmt, s, n, o);
            assert_eq!(strptime(&text, fmt), Some((s, 0, None)), "{fmt}");
        }
        // US date, epoch defaults for the missing time.
        assert_eq!(
            strptime("02/15/2024", "%m/%d/%Y"),
            parse_iso("2024-02-15").map(|(s, n, _)| (s, n, None))
        );
        // Month names, either length, case-insensitive.
        assert_eq!(
            strptime("Feb 15 2024", "%b %d %Y"),
            parse_iso("2024-02-15").map(|(s, n, _)| (s, n, None))
        );
        assert_eq!(
            strptime("february 15 2024", "%B %d %Y"),
            parse_iso("2024-02-15").map(|(s, n, _)| (s, n, None))
        );
        // 12-hour clock with %p.
        assert_eq!(
            strptime("Feb 15 2024 3:04pm", "%b %d %Y %I:%M%p"),
            parse_iso("2024-02-15T15:04").map(|(s, n, _)| (s, n, None))
        );
        // %z is kept for display; the timeline point normalizes.
        assert_eq!(
            strptime("2024-02-15 14:26:40 +0100", "%Y-%m-%d %H:%M:%S %z"),
            Some((1708003600, 0, Some(60)))
        );
        // %s is the epoch directly.
        assert_eq!(strptime("1708003600", "%s"), Some((1708003600, 0, None)));
        // Weekday names parse and defer to the date fields.
        assert_eq!(
            strptime("Thursday, February 15, 2024", "%A, %B %d, %Y"),
            parse_iso("2024-02-15").map(|(s, n, _)| (s, n, None))
        );
        // Non-matches are None: bad literal, trailing junk, bad month.
        assert_eq!(strptime("2024:02:15", "%Y-%m-%d"), None);
        assert_eq!(strptime("02/15/2024 extra", "%m/%d/%Y"), None);
        assert_eq!(strptime("13/45/2024", "%m/%d/%Y"), None);
    }

    #[test]
    fn weekdays() {
        assert_eq!(weekday(0), 4); // 1970-01-01 was a Thursday
        let (s, _, _) = parse_iso("2026-07-11").unwrap();
        assert_eq!(weekday(s), 6); // a Saturday
    }

    #[test]
    fn invalid_civil_dates_reject() {
        // 2026 is not a leap year: Feb 29 has no reading, rather than
        // silently normalizing onto March 1.
        assert_eq!(parse_iso("2026-02-29"), None);
        // A real leap day still parses.
        assert!(parse_iso("2024-02-29").is_some());
        // April has 30 days; the 31st is not a date.
        assert_eq!(parse_iso("2024-04-31"), None);
        // strptime shares the rule in its final validation.
        assert_eq!(strptime("02/31/2024", "%m/%d/%Y"), None);
        assert_eq!(strptime("2026-02-29", "%F"), None);
    }

    #[test]
    fn duration_i64_min_round_trips() {
        // secs == i64::MIN must not overflow when formatting, and the
        // text must still round-trip (spec: durations round-trip).
        let text = format_duration(i64::MIN, 0);
        assert!(!text.contains("--"), "{text}");
        assert_eq!(parse_span(&text), Some((i64::MIN, 0)));
    }

    #[test]
    fn strptime_non_ascii_no_panic() {
        // A name-parse whose candidate byte length lands inside a
        // multibyte char must fail gracefully, not panic.
        assert_eq!(strptime("Jul\u{1F389}", "%b"), None);
        // %p's two-byte names must not over-index on a non-match.
        assert_eq!(strptime("3:04xy", "%I:%M%p"), None);
    }

    #[test]
    fn strptime_non_ascii_literal() {
        // A non-ASCII format literal parses what strftime wrote.
        let (s, n, o) = parse_iso("2024-02-15").unwrap();
        let text = strftime("%Y-%m-%d год", s, n, o);
        assert_eq!(text, "2024-02-15 год");
        assert_eq!(strptime(&text, "%Y-%m-%d год"), Some((s, 0, None)));
    }

    #[test]
    fn locale_names_read_and_write() {
        let ru = crate::datenames::names("ru-RU").unwrap();
        let (s, _, _) = parse_iso("1899-10-06").unwrap();
        // the date form, the stand-alone form, the abbreviation
        assert_eq!(
            strptime_in("6 октября 1899 г.", "%d %B %Y г.", ru),
            Some((s, 0, None))
        );
        assert_eq!(
            strptime_in("Октябрь 1899", "%B %Y", ru).map(|r| r.0),
            parse_iso("1899-10-01").map(|r| r.0)
        );
        assert_eq!(
            strptime_in("6 окт. 1899", "%d %b %Y", ru),
            Some((s, 0, None))
        );
        // written in the date form, weekday too
        assert_eq!(
            strftime_in("%A, %d %B %Y", s, 0, None, ru),
            "пятница, 06 октября 1899"
        );
        // no day in the format: the stand-alone form
        assert_eq!(strftime_in("%B %Y", s, 0, None, ru), "октябрь 1899");
        assert_eq!(strftime_in("%b %Y", s, 0, None, ru), "окт. 1899");
        assert_eq!(
            strftime_in("%B %Y", s, 0, None, crate::datenames::names("pt").unwrap()),
            "outubro 1899"
        );
        // the English default reads no Russian
        assert_eq!(strptime("6 октября 1899", "%d %B %Y"), None);
        let pt = crate::datenames::names("pt-BR").unwrap();
        assert_eq!(
            strptime_in("6 de outubro de 1899", "%d de %B de %Y", pt),
            Some((s, 0, None))
        );
        // Turkish capitalizes the names inside a date, as CLDR's
        // format forms do; reading stays case-folded.
        let tr = crate::datenames::names("tr").unwrap();
        assert_eq!(
            strftime_in("%d %B %Y %A", s, 0, None, tr),
            "06 Ekim 1899 Cuma"
        );
        assert_eq!(
            strptime_in("6 ekim 1899", "%d %B %Y", tr),
            Some((s, 0, None))
        );
        // German reads CLDR's undotted stand-alone abbreviations too.
        let de = crate::datenames::names("de").unwrap();
        for text in ["6 Okt. 1899", "6 Okt 1899"] {
            assert_eq!(
                strptime_in(text, "%d %b %Y", de),
                Some((s, 0, None)),
                "{text}"
            );
        }
        let (sep, _, _) = parse_iso("1899-09-05").unwrap();
        for text in ["5 Sept. 1899", "5 Sep. 1899", "5 Sep 1899"] {
            assert_eq!(
                strptime_in(text, "%d %b %Y", de),
                Some((sep, 0, None)),
                "{text}"
            );
        }
        let zh = crate::datenames::names("zh").unwrap();
        assert_eq!(
            strptime_in("1899年10月6日", "%Y年%B%d日", zh),
            Some((s, 0, None))
        );
        assert_eq!(
            strftime_in("%Y年%B%d日 %A", s, 0, None, zh),
            "1899年十月06日 星期五"
        );
        let tr = crate::datenames::names("tr").unwrap();
        assert_eq!(
            strptime_in("6 Ekim 1899", "%d %B %Y", tr),
            Some((s, 0, None))
        );
        assert!(crate::datenames::names("pl").is_none());
        assert_eq!(
            strftime_in(
                "%d %B %Y",
                s,
                0,
                None,
                crate::datenames::names("de").unwrap()
            ),
            "06 Oktober 1899"
        );
    }
}
