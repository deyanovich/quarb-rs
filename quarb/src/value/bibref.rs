//! Reference texts read under a citation standard — `| bibref(gost)`
//! and the `?references=` lowering (spec: Reference Lists).
//!
//! A reference is one text (a bibliography's paragraph) written
//! under a standard's grammar; the parser reads the fields that
//! grammar places without doubt and leaves the rest absent, and a
//! text that does not parse as a reference at all is `None` (the
//! function's null), as `strptime` answers for a text that is no
//! date. Six standards, each an open tag the implementation
//! carries (an unknown tag is refused naming them, and none is
//! guessed from the text):
//!
//! - `gost` — GOST R 7.0.100-2018: areas separated by ` . – `,
//!   the heading `Author. Title : subtitle / responsibility`, the
//!   analytic ` // host` for an article, `Город : Издатель, год`,
//!   `320 с.` / `С. 45–52`, `Т. 5`, `№ 3`, `ISBN`, `DOI`, `URL:`
//!   with `(дата обращения: …)`, the content-and-medium note
//!   (`Текст : электронный`) or `[Электронный ресурс]`.
//! - `gb7714` — GB/T 7714-2015: `作者. 题名[M]. 出版地: 出版者,
//!   年: 页.`, the type code after the title ([M] [J] [C] [D] [N]
//!   [R] [S] [P] [EB] …, `/OL` the carrier), `刊名, 年, 卷(期):
//!   页.`, `(更新日期)[引用日期]. URL`; full-width and ASCII
//!   punctuation alike.
//! - `din1505` — DIN 1505-2: a colon after the responsible party
//!   (several parted by ` ; `, an editor marked `(Hrsg.)`), `Ort :
//!   Verlag, Jahr` (the full stops of an abbreviated place and of a
//!   publisher's initials end no sentence: `Frankfurt a. M. : S.
//!   Fischer`), the series in parentheses after the year, the
//!   ISBN after a dash, `In:` before the host of an article
//!   (`Zeitschrift 45 (1998), Nr. 3, S. 12–20`) or a contribution.
//! - `iso690` — ISO 690, in the words of its English, German and
//!   French editions: each element ends in a full stop (the
//!   responsible party, the title with its medium in brackets, the
//!   place and publisher with the year, the series, the ISBN),
//!   `In` / `In:` / `Dans` before a host, `vol.` `Bd.` `no.` `Nr.`
//!   `n°` `pp.` `S.` `p.`, the date seen in brackets and the
//!   address after `Available from:` and its counterparts.
//! - `cmos` — Chicago (bibliography entries): `Surname, Given.
//!   Title. City: Publisher, Year.`, an article `"Title." Journal
//!   vol, no. N (Year): pages.`, a DOI or URL at the end.
//! - `ams` — AMS (amsplain): `I. Surname, Title, Publisher, City,
//!   Year.`, an article `I. Surname, Title, J. Name vol (Year), no.
//!   N, pages.`.
//!
//! Numbering prefixes (`12.`, `[12]`) are stripped before the
//! parse and remembered as the entry's label.

use std::collections::HashMap;

/// The standards the implementation carries, by tag.
pub const STANDARDS: &[&str] = &["gost", "gb7714", "din1505", "iso690", "cmos", "ams"];

/// A reference as read: its list label when the text was
/// numbered, its genus, and the fields the grammar placed, under
/// the English (BibLaTeX-style) names.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Reference {
    pub label: Option<String>,
    pub genus: Option<&'static str>,
    pub fields: Vec<(&'static str, String)>,
}

impl Reference {
    fn set(&mut self, key: &'static str, value: impl Into<String>) {
        let value: String = value.into();
        let value = value.trim().trim_end_matches([',', ';']).trim().to_string();
        if value.is_empty() || self.fields.iter().any(|(k, _)| *k == key) {
            return;
        }
        self.fields.push((key, value));
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.as_str())
    }

    /// The field under the bibliography's canonical campus (what
    /// a lowered `bib` node carries): the English names map to
    /// the Latin canon the census aliases.
    pub fn campi(&self) -> Vec<(String, String)> {
        self.fields
            .iter()
            .map(|(k, v)| (campus(k).to_string(), v.clone()))
            .collect()
    }
}

/// The canonical campus of an English field name.
pub fn campus(key: &str) -> &'static str {
    match key {
        "author" => "auctor",
        "title" => "titulus",
        "year" => "annus",
        "journal" => "ephemeris",
        "booktitle" => "titulus-libri",
        "volume" => "volumen",
        "number" => "numerus",
        "pages" => "paginae",
        "publisher" => "officina",
        "address" => "locus",
        "edition" => "editio",
        "series" => "series",
        "institution" => "institutum",
        "medium" => "modus",
        "url" => "url",
        "doi" => "doi",
        "isbn" => "isbn",
        "urldate" => "urldate",
        "note" => "nota",
        _ => "nota",
    }
}

/// Parse `text` under `standard`; `Err` names the standards for a
/// tag the implementation lacks, `Ok(None)` a text that is no
/// reference under the grammar.
pub fn parse(standard: &str, text: &str) -> Result<Option<Reference>, String> {
    if !STANDARDS.contains(&standard) {
        return Err(format!(
            "bibref: unknown standard {standard:?} — this build reads {}",
            STANDARDS.join(", ")
        ));
    }
    let text = normalize(text);
    let (label, body) = strip_label(&text);
    let body = body.trim();
    if body.chars().filter(|c| c.is_alphabetic()).count() < 4 {
        return Ok(None);
    }
    let mut r = match standard {
        "gost" => gost(body),
        "gb7714" => gb7714(body),
        "din1505" => din1505(body),
        "iso690" => iso690(body),
        "cmos" => cmos(body),
        "ams" => ams(body),
        other => {
            return Err(format!(
                "bibref: unknown standard {other:?} — this build reads {}",
                STANDARDS.join(", ")
            ));
        }
    };
    if let Some(r) = r.as_mut() {
        r.label = label;
    }
    Ok(r)
}

/// Whitespace collapsed; full-width punctuation and the dashes a
/// standard admits brought to one spelling.
fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_space = true;
    for c in text.chars() {
        let c = match c {
            '\u{FF0E}' => '.',
            '\u{FF1A}' => ':',
            '\u{FF0C}' => ',',
            '\u{FF1B}' => ';',
            '\u{FF08}' => '(',
            '\u{FF09}' => ')',
            '\u{FF3B}' | '\u{3010}' => '[',
            '\u{FF3D}' | '\u{3011}' => ']',
            '\u{3002}' => '.',
            '\u{2013}' | '\u{2014}' | '\u{2012}' | '\u{2015}' => '–',
            '\u{00A0}' | '\u{3000}' => ' ',
            c => c,
        };
        if c.is_whitespace() {
            if !last_space {
                out.push(' ');
            }
            last_space = true;
        } else {
            out.push(c);
            last_space = false;
        }
    }
    out.trim().to_string()
}

/// `12.`, `12)`, `[12]`, `12` + tab/space before a capital or a
/// CJK start: the entry's number, off the text.
fn strip_label(text: &str) -> (Option<String>, &str) {
    let t = text.trim_start();
    if let Some(rest) = t.strip_prefix('[') {
        let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !n.is_empty()
            && let Some(after) = rest[n.len()..].strip_prefix(']')
        {
            return (Some(n), after.trim_start());
        }
    }
    let n: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    if !n.is_empty() && n.len() <= 4 {
        let rest = &t[n.len()..];
        if let Some(after) = rest.strip_prefix('.').or_else(|| rest.strip_prefix(')')) {
            // `12. Author` — but not a year opening a text.
            let after = after.trim_start();
            if n.len() <= 3 && after.chars().next().is_some_and(|c| !c.is_ascii_digit()) {
                return (Some(n), after);
            }
        }
    }
    (None, t)
}

fn year_in(s: &str) -> Option<String> {
    // The last four-digit year in the text, 1500–2099.
    let b = s.as_bytes();
    let mut found = None;
    let mut i = 0;
    while i + 4 <= b.len() {
        if b[i..i + 4].iter().all(u8::is_ascii_digit)
            && (i == 0 || !b[i - 1].is_ascii_digit())
            && (i + 4 == b.len() || !b[i + 4].is_ascii_digit())
        {
            let y: u32 = s[i..i + 4].parse().unwrap_or(0);
            if (1500..=2099).contains(&y) {
                found = Some(s[i..i + 4].to_string());
            }
        }
        i += 1;
    }
    found
}

fn first_year(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut i = 0;
    while i + 4 <= b.len() {
        if b[i..i + 4].iter().all(u8::is_ascii_digit)
            && (i == 0 || !b[i - 1].is_ascii_digit())
            && (i + 4 == b.len() || !b[i + 4].is_ascii_digit())
        {
            let y: u32 = s[i..i + 4].parse().unwrap_or(0);
            if (1500..=2099).contains(&y) {
                return Some(s[i..i + 4].to_string());
            }
        }
        i += 1;
    }
    None
}

/// A year before 1500 at the one place the two standards fix for
/// the year, after the publisher's comma (`Foligno : Numeister,
/// 1472`): four digits that close their element, the end, a full
/// stop, a comma, a semicolon or a closing bracket after them.
/// Answers where the year stands, and the year.
///
/// [`year_in`] and [`first_year`] take 1500 to 2099 alone, the guard
/// that keeps a count of pages or a number of a series from reading
/// as a year wherever four digits stand. Here the year's place is
/// not in doubt, and the Readings ask for "a year" with no bound: an
/// entry of a book printed before 1500 was no entry, null with no
/// word of why (the review of 2026-12-17, values B9).
fn early_year_after_comma(s: &str) -> Option<(usize, String)> {
    let b = s.as_bytes();
    let mut from = 0;
    while let Some(c) = s[from..].find(',') {
        let comma = from + c;
        from = comma + 1;
        let rest = &s[comma + 1..];
        let start = comma + 1 + (rest.len() - rest.trim_start().len());
        let digits = b[start..].iter().take_while(|c| c.is_ascii_digit()).count();
        let end = start + digits;
        let closes = match b.get(end) {
            None => true,
            Some(c) => matches!(c, b'.' | b',' | b';' | b')' | b']'),
        };
        if digits == 4
            && closes
            && s[start..end]
                .parse::<u32>()
                .is_ok_and(|y| (1000..1500).contains(&y))
        {
            return Some((start, s[start..end].to_string()));
        }
    }
    None
}

/// The year of an imprint's `Publisher, Year`, and where it stands:
/// the first of 1500 to 2099, or an earlier one after the comma.
fn imprint_year(publisher_year: &str) -> Option<(usize, String)> {
    match first_year(publisher_year) {
        Some(year) => publisher_year.find(&year).map(|y| (y, year)),
        None => early_year_after_comma(publisher_year),
    }
}

/// The year an entry of DIN 1505-2 or ISO 690 is accepted by: the
/// last of 1500 to 2099 anywhere in it, or an earlier one in an
/// imprint's place, a colon standing before its comma.
fn entry_year(s: &str) -> Option<String> {
    year_in(s).or_else(|| {
        let (at, year) = early_year_after_comma(s)?;
        s[..at].contains(':').then_some(year)
    })
}

fn find_url(s: &str) -> Option<String> {
    let start = s.find("http://").or_else(|| s.find("https://"))?;
    // To the next space; a parenthesis inside a URL (Wikisource's
    // `(Пушкин)`) stays, an unbalanced closing one at the end is
    // the text's.
    let mut url: String = s[start..]
        .chars()
        .take_while(|c| !c.is_whitespace() && *c != '[' && *c != ']')
        .collect();
    while url.ends_with(')') && url.matches(')').count() > url.matches('(').count() {
        url.pop();
    }
    Some(url.trim_end_matches(['.', ',', ';']).to_string())
}

fn find_doi(s: &str) -> Option<String> {
    let i = s.find("10.").filter(|&i| {
        let before = &s[..i];
        before.to_ascii_lowercase().contains("doi") || before.ends_with('/')
    })?;
    let doi: String = s[i..]
        .chars()
        .take_while(|c| !c.is_whitespace() && *c != '(' && *c != ')')
        .collect();
    Some(doi.trim_end_matches(['.', ',', ';']).to_string())
}

fn pages_range(s: &str) -> Option<String> {
    // `45–52`, `45-52`, `45`.
    let t = s.trim().trim_end_matches('.');
    let ok = !t.is_empty()
        && t.chars()
            .all(|c| c.is_ascii_digit() || c == '–' || c == '-')
        && t.chars().next().is_some_and(|c| c.is_ascii_digit());
    ok.then(|| t.replace('-', "–"))
}

/// The pages of an entry as they are read: a span, and each further
/// span that goes on upward from the last, `46-49, 64-66`, kept
/// whole in the order written, each with its dash, a comma and a
/// space between them. A number that does not go on upward is no
/// further page: an edition's, a year's. (Every reader kept one span
/// and dropped the rest in silence, and GOST's lost the field, 0.77.0
/// too; lang's finding R2 of 2026-12-08.)
#[derive(Default)]
struct Pages {
    text: String,
    last: u64,
}

impl Pages {
    /// Take `span` where it is one and goes on from what is held.
    fn take(&mut self, span: &str) -> bool {
        let Some(written) = pages_range(span) else {
            return false;
        };
        let (lo, hi) = span_bounds(&written);
        if !self.text.is_empty() {
            if lo <= self.last {
                return false;
            }
            self.text.push_str(", ");
        }
        self.text.push_str(&written);
        self.last = hi;
        true
    }

    fn done(self) -> Option<String> {
        (!self.text.is_empty()).then_some(self.text)
    }
}

/// The first and the last number of a span of pages.
fn span_bounds(span: &str) -> (u64, u64) {
    let mut numbers = span
        .split(['–', '-'])
        .filter_map(|n| n.trim().parse::<u64>().ok());
    let first = numbers.next().unwrap_or(0);
    (first, numbers.next_back().unwrap_or(first))
}

/// The run of digits and dashes `s` opens with, a span of pages as
/// it is written.
fn page_run(s: &str) -> &str {
    let end = s
        .char_indices()
        .find(|(_, c)| !(c.is_ascii_digit() || *c == '–' || *c == '-'))
        .map_or(s.len(), |(i, _)| i);
    &s[..end]
}

/// The pages `s` opens with: a span, and the further spans after a
/// comma. What follows a span ends it: the end, a full stop, a
/// space.
fn leading_spans(s: &str) -> Option<String> {
    let s = s.trim_start();
    let mut pages = Pages::default();
    let run = page_run(s);
    if !pages.take(run) {
        return None;
    }
    let mut rest = &s[run.len()..];
    while let Some(next) = rest.strip_prefix(',').map(str::trim_start) {
        let span = page_run(next);
        let ends = next[span.len()..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        if !ends || !pages.take(span) {
            break;
        }
        rest = &next[span.len()..];
    }
    pages.done()
}

/// A text that is spans of pages and nothing else, `45–52`,
/// `161–176, 180–182`.
fn page_spans(s: &str) -> Option<String> {
    let mut pages = Pages::default();
    for span in s.trim().trim_end_matches('.').split(',') {
        if !pages.take(span.trim()) {
            return None;
        }
    }
    pages.done()
}

// ---------------------------------------------------------------
// GOST R 7.0.100-2018
// ---------------------------------------------------------------

/// The areas of a GOST reference: split at ` . – ` (the area
/// separator; a hyphen reads as the dash too).
fn gost_areas(body: &str) -> Vec<String> {
    let mut areas = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = body.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        // `. – ` or `. - ` — not inside an URL.
        if chars[i] == '.'
            && i + 3 < chars.len()
            && chars[i + 1] == ' '
            && (chars[i + 2] == '–' || chars[i + 2] == '-')
            && chars[i + 3] == ' '
        {
            areas.push(cur.trim().to_string());
            cur.clear();
            i += 4;
            continue;
        }
        cur.push(chars[i]);
        i += 1;
    }
    let tail = cur.trim().trim_end_matches('.').trim().to_string();
    if !tail.is_empty() {
        areas.push(tail);
    }
    areas
}

/// The 7.1 shape split at sentence ends, an initial's period kept
/// with its name and the heading (name and title) as one area.
fn gost_sentences(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = body.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        cur.push(c);
        if c == '.' && chars.get(i + 1) == Some(&' ') {
            let word: String = cur
                .trim_end_matches('.')
                .rsplit(|c: char| c.is_whitespace())
                .next()
                .unwrap_or("")
                .to_string();
            // An initial, a place abbreviation (`М.`, `Л.`, `СПб.`),
            // `с.`/`С.`/`Т.`/`Вып.` keep their sentence.
            let core = word.trim_end_matches(',');
            let initial =
                core.chars().count() <= 2 && core.chars().next().is_some_and(char::is_uppercase);
            let abbr = matches!(
                core,
                "СПб"
                    | "Пг"
                    | "с"
                    | "С"
                    | "Т"
                    | "Вып"
                    | "Кн"
                    | "Ч"
                    | "изд"
                    | "ред"
                    | "пер"
                    | "т"
                    | "др"
                    | "сост"
            );
            if !initial && !abbr {
                out.push(cur.trim().trim_end_matches('.').trim().to_string());
                cur.clear();
                i += 2;
                continue;
            }
        }
        i += 1;
    }
    let tail = cur.trim().trim_end_matches('.').trim().to_string();
    if !tail.is_empty() {
        out.push(tail);
    }
    // The heading and the title are one area: rejoin the first
    // two when the first is a bare name.
    if out.len() >= 2
        && gost_heading(&out[0]).is_none()
        && gost_heading(&format!("{}. {}", out[0], out[1])).is_some()
    {
        let joined = format!("{}. {}", out[0], out[1]);
        out.splice(0..2, [joined]);
    }
    out
}

/// `Фамилия, И. О. Заглавие` → (`Фамилия, И. О.`, `Заглавие`): the
/// surname (one or two words, a comma after it or not) and every
/// initial that follows, each a capital or a digraph with a
/// period; `None` when the heading opens with no such name.
fn gost_heading(heading: &str) -> Option<(String, &str)> {
    let h = heading.trim();
    let mut rest = h;
    let is_initial = |w: &str| {
        let core = w.trim_end_matches(',').trim_end_matches('.');
        w.ends_with('.')
            && !core.is_empty()
            && core.chars().count() <= 2
            && core.chars().next().is_some_and(char::is_uppercase)
            && core.chars().all(char::is_alphabetic)
    };
    let mut words = 0;
    let mut author = String::new();
    loop {
        let w: String = rest.chars().take_while(|c| !c.is_whitespace()).collect();
        if w.is_empty() || is_initial(&w) {
            break;
        }
        if words >= 2 || !w.chars().next().is_some_and(char::is_uppercase) {
            return None;
        }
        author.push_str(&w);
        author.push(' ');
        rest = rest[w.len()..].trim_start();
        words += 1;
    }
    if words == 0 {
        return None;
    }
    let mut initials = 0;
    loop {
        let w: String = rest.chars().take_while(|c| !c.is_whitespace()).collect();
        if !is_initial(&w) || w.ends_with(',') {
            break;
        }
        author.push_str(&w);
        author.push(' ');
        rest = rest[w.len()..].trim_start();
        initials += 1;
    }
    if initials == 0 {
        return None;
    }
    let author = author.trim().trim_end_matches(',').to_string();
    let title = rest.trim();
    (!title.is_empty()).then_some((author, title))
}

/// `Фамилия, И. О.` / `Фамилия И. О.` — a name with initials.
fn looks_like_person(s: &str) -> bool {
    let s = s.trim();
    let has_initial = s.split_whitespace().any(|w| {
        w.len() <= 3 && w.ends_with('.') && w.chars().next().is_some_and(char::is_uppercase)
    });
    let first_upper = s.chars().next().is_some_and(char::is_uppercase);
    has_initial && first_upper && !s.contains(':') && s.chars().count() < 60
}

fn gost(body: &str) -> Option<Reference> {
    let mut areas = gost_areas(body);
    let dashed = areas.len() >= 2;
    if !dashed {
        // GOST 7.1's shape, periods for areas: `Пушкин А. С.
        // Капитанская дочка. М.: Наука, 1964. 285 с.` — the
        // sentences after the heading become the areas.
        areas = gost_sentences(body);
    }
    let head = areas.first()?.as_str();
    // An entry has areas after its heading and one of the
    // heading's own marks: a person, a responsibility statement
    // (` / `), an analytic host (` // `), or a publication area.
    // In the 7.1 shape (no dashed areas) the heading's name is the
    // one mark; a publication area alone is any style's.
    let marked = head.contains(" / ")
        || head.contains(" // ")
        || gost_heading(head).is_some()
        || (dashed
            && areas
                .iter()
                .skip(1)
                .any(|a| a.contains(':') && year_in(a).is_some()));
    if head.is_empty() || areas.len() < 2 || !marked {
        return None;
    }
    let mut r = Reference::default();
    // The heading: `Author. Title : subtitle / responsibility // host`.
    let (heading, host) = match head.split_once(" // ") {
        Some((h, host)) => (h, Some(host)),
        None => (head, None),
    };
    let (heading, responsibility) = match heading.split_once(" / ") {
        Some((h, resp)) => (h, Some(resp)),
        None => (heading, None),
    };
    // The author is the heading's first sentence when it reads as
    // a person; the title the rest.
    // The split eats the sentence period; the initial keeps it.
    // The heading is a surname and its initials — each a capital
    // (a digraph like `Ю.`/`Ya.` too) closed by a period, with a
    // comma after the surname in 7.0.100 and none in 7.1 — so a
    // period that closes an initial does not end it; the title
    // begins after the last initial.
    let (author, title) = match gost_heading(heading) {
        Some((a, t)) => (Some(a), t),
        None => (None, heading.trim()),
    };
    let mut title = title.to_string();
    let mut medium: Option<String> = None;
    if let Some(i) = title.find("[Электронный ресурс]") {
        medium = Some("электронный".into());
        title = format!(
            "{} {}",
            &title[..i],
            &title[i + "[Электронный ресурс]".len()..]
        );
    }
    let title = normalize(&title);
    if title.is_empty() {
        return None;
    }
    if let Some(a) = author {
        r.set("author", a);
    } else if let Some(resp) = responsibility
        && looks_like_person(resp.split(',').next().unwrap_or(resp))
    {
        r.set("author", resp.split(" ; ").next().unwrap_or(resp));
    }
    r.set("title", title.as_str());
    let mut genus = if host.is_some() { "article" } else { "book" };
    if title.starts_with("ГОСТ") || title.starts_with("ISO ") {
        genus = "standard";
    }
    if let Some(resp) = responsibility
        && (resp.contains("дис.") || resp.contains("диссертац"))
    {
        genus = "thesis";
    }
    if body.contains(" : дис. ") || body.contains(": дис. ") || body.contains("автореф. дис.")
    {
        genus = "thesis";
    }
    if let Some(host) = host {
        // `Журнал. – 2019. – Т. 5, № 3. – С. 45–52` continues in the
        // areas; the host's name is the text before the first area
        // break, which the split already made the heading's tail.
        r.set("journal", host.trim());
    }
    for area in areas.iter().skip(1) {
        let a = area.trim();
        let lower = a.to_lowercase();
        if let Some(rest) = a.strip_prefix("URL:").or_else(|| a.strip_prefix("URL :")) {
            if let Some(u) = find_url(rest) {
                r.set("url", u);
            }
            if let Some(i) = rest.find("дата обращения:") {
                let d: String = rest[i + "дата обращения:".len()..]
                    .chars()
                    .skip_while(|c| c.is_whitespace())
                    .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
                    .collect();
                r.set("urldate", d);
            }
            continue;
        }
        if let Some(rest) = a.strip_prefix("DOI:").or_else(|| a.strip_prefix("DOI ")) {
            r.set("doi", rest.trim());
            continue;
        }
        if let Some(rest) = a.strip_prefix("ISBN") {
            r.set("isbn", rest.trim());
            continue;
        }
        if lower.starts_with("текст :")
            || lower.starts_with("текст:")
            || lower.starts_with("изображение")
        {
            medium = Some(a.split(':').nth(1).unwrap_or("").trim().to_string());
            continue;
        }
        // Pages: `320 с.` (a book's extent), `С. 45–52` (an
        // article's range).
        if let Some(p) = a.strip_prefix("С.").or_else(|| a.strip_prefix("C.")) {
            if let Some(p) = page_spans(p) {
                r.set("pages", p);
            }
            continue;
        }
        if let Some(n) = a.strip_suffix(" с.").or_else(|| a.strip_suffix(" с")) {
            if n.chars().all(|c| c.is_ascii_digit() || c == ' ') {
                r.set("pages", n.trim());
                continue;
            }
        }
        // Volume and number: `Т. 5, № 3`, `Вып. 2`, `№ 3`.
        if a.starts_with("Т.")
            || a.starts_with("№")
            || a.starts_with("Вып.")
            || a.starts_with("Кн.")
        {
            for part in a.split(',') {
                let part = part.trim();
                if let Some(v) = part.strip_prefix("Т.") {
                    r.set("volume", v.trim());
                } else if let Some(n) = part.strip_prefix("№") {
                    r.set("number", n.trim());
                } else if let Some(n) = part.strip_prefix("Вып.") {
                    r.set("number", n.trim());
                }
            }
            continue;
        }
        // A bare year area (an article's), or the publication area
        // `Город : Издатель, 2019`.
        if a.len() == 4 && a.chars().all(|c| c.is_ascii_digit()) {
            r.set("year", a);
            continue;
        }
        // The publication area: `Город : Издатель, 2019`, or 7.1's
        // `М.: Наука, 1964`; the first year of a span.
        if let Some((place, rest)) = a.split_once(" : ").or_else(|| a.split_once(':'))
            && !place.trim().contains(' ')
            && let Some(y) = first_year(rest)
        {
            let year_at = rest.find(&y).unwrap_or(rest.len());
            r.set("address", place.trim());
            r.set("publisher", rest[..year_at].trim().trim_end_matches(','));
            r.set("year", y);
            continue;
        }
        if lower.contains("изд.") && (lower.contains("-е") || lower.contains("перераб"))
        {
            r.set("edition", a);
            continue;
        }
    }
    if r.get("year").is_none() {
        // Not the access date: the text before the `URL:` area.
        let before_url = body.split("URL:").next().unwrap_or(body);
        if let Some(y) = first_year(before_url) {
            r.set("year", y);
        }
    }
    if let Some(m) = medium {
        r.set("medium", m);
    }
    r.genus = Some(genus);
    Some(r)
}

// ---------------------------------------------------------------
// GB/T 7714-2015
// ---------------------------------------------------------------

fn gb_genus(code: &str) -> Option<&'static str> {
    Some(match code {
        "M" => "book",
        "J" => "article",
        "C" => "inproceedings",
        "D" => "thesis",
        "N" => "newspaper",
        "R" => "report",
        "S" => "standard",
        "P" => "patent",
        "EB" => "online",
        "DB" => "database",
        "CP" => "software",
        "A" => "incollection",
        "G" => "collection",
        "Z" => "misc",
        _ => return None,
    })
}

fn gb7714(body: &str) -> Option<Reference> {
    // The type code after the title: `[M]`, `[J]`, `[EB/OL]`.
    let (code_at, code, carrier, after_code) = {
        let mut found = None;
        let mut i = 0;
        while let Some(off) = body[i..].find('[') {
            let at = i + off;
            let end = match body[at..].find(']') {
                Some(e) => at + e,
                None => break,
            };
            let inner = &body[at + 1..end];
            let (code, carrier) = match inner.split_once('/') {
                Some((c, k)) => (c, Some(k)),
                None => (inner, None),
            };
            if gb_genus(code).is_some()
                && carrier.is_none_or(|k| matches!(k, "OL" | "DK" | "MT" | "CD"))
            {
                found = Some((
                    at,
                    code.to_string(),
                    carrier.map(str::to_string),
                    body[end + 1..].to_string(),
                ));
                break;
            }
            i = end + 1;
        }
        found?
    };
    let before = body[..code_at].trim();
    let mut r = Reference::default();
    // `作者. 题名` — the author ends at the first `. ` (a CJK
    // author list has no space: `王明, 李华. 题名`).
    let (author, title) = match before.split_once(". ") {
        Some((a, t)) if !a.is_empty() => (Some(a.trim()), t.trim()),
        _ => match before.find(".") {
            Some(i) if i > 0 && !before[..i].contains(' ') => {
                (Some(before[..i].trim()), before[i + 1..].trim())
            }
            _ => (None, before),
        },
    };
    if title.is_empty() {
        return None;
    }
    if let Some(a) = author {
        r.set("author", a);
    }
    r.set("title", title);
    if let Some(k) = &carrier {
        r.set("medium", k.as_str());
    }
    r.genus = gb_genus(&code);
    let rest = after_code.trim().trim_start_matches('.').trim();
    // The dates: `(更新日期)[引用日期]`.
    let mut rest_s = rest.to_string();
    if let Some(open) = rest_s.find('(')
        && let Some(close) = rest_s[open..].find(')')
    {
        let d = rest_s[open + 1..open + close].trim().to_string();
        if d.len() >= 4 && d.chars().take(4).all(|c| c.is_ascii_digit()) {
            r.set("year", &d[..4]);
            rest_s = format!("{} {}", &rest_s[..open], &rest_s[open + close + 1..]);
        }
    }
    if let Some(open) = rest_s.find('[')
        && let Some(close) = rest_s[open..].find(']')
    {
        let d = rest_s[open + 1..open + close].trim().to_string();
        if d.len() >= 4 && d.chars().take(4).all(|c| c.is_ascii_digit()) {
            r.set("urldate", d);
            rest_s = format!("{} {}", &rest_s[..open], &rest_s[open + close + 1..]);
        }
    }
    if let Some(u) = find_url(&rest_s) {
        r.set("url", u.clone());
        rest_s = rest_s.replace(&u, "");
    }
    if let Some(d) = find_doi(&rest_s) {
        r.set("doi", d);
    }
    let rest = normalize(&rest_s);
    let rest = rest.trim().trim_end_matches('.').trim();
    match code.as_str() {
        "J" | "N" => {
            // `刊名, 年, 卷(期): 页` or `报纸名, 年-月-日(版次)`.
            let mut parts = rest.split(',').map(str::trim);
            if let Some(j) = parts.next().filter(|j| !j.is_empty()) {
                r.set("journal", j);
            }
            let mut cited = Pages::default();
            for p in parts {
                // (a further span of the pages, `185-188, 190-192`)
                if !cited.text.is_empty() && cited.take(p) {
                    continue;
                }
                if r.get("year").is_none()
                    && year_in(p).is_some()
                    && p.chars().take(4).all(|c| c.is_ascii_digit())
                {
                    r.set("year", &p[..4]);
                    continue;
                }
                // `卷(期): 页`
                let (vol_no, pages) = match p.split_once(':') {
                    Some((v, pg)) => (v.trim(), Some(pg.trim())),
                    None => (p, None),
                };
                if let Some((v, n)) = vol_no.split_once('(') {
                    if !v.trim().is_empty() {
                        r.set("volume", v.trim());
                    }
                    r.set("number", n.trim_end_matches(')').trim());
                } else if !vol_no.is_empty() && vol_no.chars().all(|c| c.is_ascii_digit()) {
                    r.set("volume", vol_no);
                }
                if let Some(pg) = pages {
                    cited.take(pg);
                }
            }
            if let Some(pg) = cited.done() {
                r.set("pages", pg);
            }
        }
        _ => {
            // `出版地: 出版者, 年: 页` (a thesis `学位授予单位`, a
            // report `机构`).
            // (the further spans of the cited pages, `年: 12-15,
            // 20-22`, are set aside before the year is looked for)
            let mut rest = rest;
            let mut further: Vec<&str> = Vec::new();
            while let Some((before, last)) = rest.rsplit_once(',')
                && pages_range(last.trim()).is_some()
                && before
                    .rsplit_once(':')
                    .is_some_and(|(_, held)| page_spans(held).is_some())
            {
                further.push(last.trim());
                rest = before;
            }
            let (place_pub, year_pages) = match rest.rsplit_once(',') {
                Some((a, b)) if year_in(b).is_some() => (a.trim(), b.trim()),
                _ => (rest, ""),
            };
            if let Some((place, publisher)) = place_pub.split_once(':') {
                r.set("address", place.trim());
                r.set("publisher", publisher.trim());
            } else if !place_pub.is_empty() && !year_pages.is_empty() {
                r.set("publisher", place_pub);
            }
            let (year, pages) = match year_pages.split_once(':') {
                Some((y, p)) => (y.trim(), Some(p.trim())),
                None => (year_pages, None),
            };
            if let Some(y) = year_in(year) {
                r.set("year", y);
            }
            let mut cited = Pages::default();
            if pages.is_some_and(|pg| cited.take(pg)) {
                for span in further.iter().rev() {
                    cited.take(span);
                }
            }
            if let Some(pg) = cited.done() {
                r.set("pages", pg);
            }
        }
    }
    if r.get("year").is_none()
        && let Some(y) = year_in(body)
    {
        r.set("year", y);
    }
    Some(r)
}

// ---------------------------------------------------------------
// Chicago (bibliography entries)
// ---------------------------------------------------------------

/// `Surname, Given`, `Surname, Given, and Given Surname` — a name
/// list opening with an inverted name.
fn cmos_author(s: &str) -> bool {
    let s = s.trim();
    let Some((surname, rest)) = s.split_once(", ") else {
        return false;
    };
    // The surname stands first; a part that opens with an initial
    // (`G. Cantor, Über …`) is the AMS order, not Chicago's.
    let opens_with_initial = surname
        .split_whitespace()
        .next()
        .is_some_and(|w| w.ends_with('.') && w.chars().filter(|c| c.is_alphabetic()).count() <= 2);
    let ok_surname = !surname.is_empty()
        && surname.chars().next().is_some_and(char::is_uppercase)
        && surname.split_whitespace().count() <= 3
        && !surname.contains('"')
        && !opens_with_initial;
    let rest_ok = rest.chars().next().is_some_and(|c| c.is_uppercase()) && !rest.contains('"');
    ok_surname && rest_ok && s.chars().count() < 120
}

/// Sentences of a Chicago entry: split at `. ` outside quotes and
/// parentheses, an initial's period kept with its name.
fn cmos_segments(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = s.chars().collect();
    let mut in_quote = false;
    let mut depth = 0i32;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let was_quoted = in_quote;
        match c {
            '"' => in_quote = !in_quote,
            '“' => in_quote = true,
            '”' => in_quote = false,
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        cur.push(c);
        // A closing quote after the period that ends the quoted
        // title (`"Title." Journal`) ends the segment too.
        if was_quoted
            && !in_quote
            && (c == '"' || c == '”')
            && cur.trim_end_matches(['"', '”']).ends_with('.')
            && chars.get(i + 1) == Some(&' ')
        {
            out.push(cur.trim().to_string());
            cur.clear();
            i += 2;
            continue;
        }
        if c == '.' && !in_quote && depth <= 0 && chars.get(i + 1) == Some(&' ') {
            // An initial (`J.`) or an abbreviation (`no.`, `vol.`,
            // `ed.`, `trans.`) does not end a segment.
            let word: String = cur
                .trim_end_matches('.')
                .rsplit(|c: char| c.is_whitespace())
                .next()
                .unwrap_or("")
                .to_string();
            let abbr = word.chars().count() == 1
                || matches!(
                    word.to_ascii_lowercase().as_str(),
                    "no" | "vol"
                        | "ed"
                        | "eds"
                        | "trans"
                        | "rev"
                        | "comp"
                        | "jr"
                        | "st"
                        | "mr"
                        | "mrs"
                        | "dr"
                        | "pp"
                        | "p"
                        | "ch"
                        | "chap"
                        | "sec"
                );
            if !abbr {
                out.push(cur.trim().to_string());
                cur.clear();
                i += 2;
                continue;
            }
        }
        i += 1;
    }
    let tail = cur.trim().to_string();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

fn cmos(body: &str) -> Option<Reference> {
    // A Chicago entry dates itself; prose seldom does.
    year_in(body)?;
    let segs = cmos_segments(body);
    if segs.is_empty() {
        return None;
    }
    let mut r = Reference::default();
    let mut idx = 0;
    // An inverted name — or, with the title and an imprint still
    // to come, a one-word author (the ancients: `Herodotus. The
    // Histories. …`).
    let one_word = |s: &str| {
        let s = s.trim_end_matches('.');
        !s.is_empty()
            && !s.contains([' ', ',', '"', '“'])
            && s.chars().next().is_some_and(char::is_uppercase)
            && s.chars().count() <= 30
    };
    if cmos_author(&segs[0]) || (segs.len() >= 3 && one_word(&segs[0])) {
        r.set("author", segs[0].trim_end_matches('.'));
        idx = 1;
    }
    let Some(title_seg) = segs.get(idx) else {
        return None;
    };
    let quoted = title_seg.starts_with('"') || title_seg.starts_with('“');
    let title = title_seg
        .trim()
        .trim_matches(|c| c == '"' || c == '“' || c == '”')
        .trim_end_matches('.')
        .trim()
        .to_string();
    // An entry names its author or quotes its title; a prose
    // sentence with a year in it does neither.
    if title.is_empty() || (r.get("author").is_none() && !quoted) {
        return None;
    }
    r.set("title", title);
    idx += 1;
    let tail = segs[idx..].join(" ");
    if let Some(d) = find_doi(&tail) {
        r.set("doi", d);
    } else if let Some(u) = find_url(&tail) {
        r.set("url", u);
    }
    if quoted {
        // `Journal vol, no. N (Year): pages.` — or a chapter `In
        // Book, edited by …, pages. City: Publisher, Year.`
        let rest = segs.get(idx).map(String::as_str).unwrap_or("");
        if let Some(book) = rest.strip_prefix("In ") {
            r.genus = Some("incollection");
            r.set("booktitle", book.split(',').next().unwrap_or(book));
            // `…, edited by X, 101–159.`: the pages close the part.
            // (the last span is the anchor, as it was, and a span
            // before it is a page where it stands below it)
            let mut closing: Vec<String> = Vec::new();
            let mut first = u64::MAX;
            for part in book.rsplit(',') {
                let part = part.trim().trim_end_matches('.');
                let Some(span) = pages_range(part) else {
                    break;
                };
                let (lo, hi) = span_bounds(&span);
                if hi >= first {
                    break;
                }
                first = lo;
                closing.push(span);
            }
            if !closing.is_empty() {
                closing.reverse();
                r.set("pages", closing.join(", "));
            }
            if let Some(y) = year_in(&tail) {
                r.set("year", y);
            }
            if let Some(i) = tail.rfind(": ")
                && let Some((place, publisher)) = tail[..i]
                    .rsplit_once(". ")
                    .map(|(_, p)| p)
                    .unwrap_or(&tail[..i])
                    .split_once(": ")
            {
                r.set("address", place);
                r.set("publisher", publisher.trim_end_matches(','));
            }
        } else {
            r.genus = Some("article");
            if let Some(open) = rest.find('(')
                && let Some(close) = rest[open..].find(')')
            {
                let before = rest[..open].trim();
                let year = rest[open + 1..open + close].trim();
                if let Some(y) = year_in(year) {
                    r.set("year", y);
                }
                let after = rest[open + close + 1..]
                    .trim()
                    .trim_start_matches(':')
                    .trim();
                if let Some(p) = leading_spans(after) {
                    r.set("pages", p);
                }
                // `Journal 12, no. 3`
                let (journal_vol, number) = match before.split_once(", no. ") {
                    Some((jv, n)) => (jv.trim(), Some(n.trim())),
                    None => (before, None),
                };
                let (journal, vol) = match journal_vol.rsplit_once(' ') {
                    Some((j, v)) if v.chars().all(|c| c.is_ascii_digit()) => (j, Some(v)),
                    _ => (journal_vol, None),
                };
                r.set("journal", journal);
                if let Some(v) = vol {
                    r.set("volume", v);
                }
                if let Some(n) = number {
                    r.set("number", n);
                }
            } else if !rest.is_empty() {
                r.set("journal", rest.split(',').next().unwrap_or(rest));
                if let Some(y) = year_in(&tail) {
                    r.set("year", y);
                }
            }
        }
    } else {
        r.genus = Some("book");
        // The remaining segments: `Vol. 1.`, `2nd ed.`, `Translated
        // by …`, `City: Publisher, Year.`
        for seg in &segs[idx..] {
            let mut seg = seg.trim_end_matches('.').trim();
            // `Vol. 1.` glues to the next sentence (the abbreviation
            // rule): the volume, then the rest.
            if let Some(v) = seg.strip_prefix("Vol. ") {
                let (num, rest) = v.split_once(". ").unwrap_or((v, ""));
                r.set("volume", num);
                seg = rest.trim();
                if seg.is_empty() {
                    continue;
                }
            }
            if seg.ends_with(" ed") || seg.ends_with(" edition") {
                r.set("edition", seg);
            } else if let Some((place, pub_year)) = seg.split_once(": ")
                && let Some(y) = year_in(pub_year)
                && pub_year.trim_end_matches('.').ends_with(&y)
            {
                r.set("address", place);
                r.set(
                    "publisher",
                    pub_year[..pub_year.len() - 4].trim().trim_end_matches(','),
                );
                r.set("year", y);
            }
        }
        if r.get("year").is_none()
            && let Some(y) = year_in(&tail)
        {
            r.set("year", y);
        }
    }
    Some(r)
}

// ---------------------------------------------------------------
// AMS (amsplain)
// ---------------------------------------------------------------

/// `I. Surname`, `I. J. Surname and K. Other` — initials before
/// surnames.
fn ams_author(s: &str) -> bool {
    let s = s.trim();
    let words: Vec<&str> = s.split_whitespace().collect();
    let is_initial = |w: &str| {
        w.ends_with('.')
            && w.chars().next().is_some_and(char::is_uppercase)
            && w.chars().filter(|c| c.is_alphabetic()).count() <= 2
            && w.chars().all(|c| c.is_alphabetic() || c == '.' || c == '-')
    };
    let initials = words.iter().filter(|w| is_initial(w)).count();
    initials >= 1
        && words.first().is_some_and(|w| is_initial(w))
        && !s.contains('(')
        && s.chars().count() < 120
}

fn ams(body: &str) -> Option<Reference> {
    year_in(body)?;
    let body = body.trim().trim_end_matches('.');
    // Commas outside parentheses are the field separators.
    let mut parts: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    for c in body.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if c == ',' && depth <= 0 {
            parts.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    if !cur.trim().is_empty() {
        parts.push(cur.trim().to_string());
    }
    if parts.len() < 2 {
        return None;
    }
    // An AMS entry opens with its authors (initials before the
    // surnames); without them the comma fields name nothing.
    if !ams_author(&parts[0]) {
        return None;
    }
    let mut r = Reference::default();
    r.set("author", parts[0].as_str());
    let mut idx = 1;
    let title = parts.get(idx)?.trim();
    if title.is_empty() || !title.chars().next().is_some_and(|c| c.is_alphabetic()) {
        return None;
    }
    r.set("title", title);
    idx += 1;
    let rest: Vec<&str> = parts[idx..].iter().map(String::as_str).collect();
    let tail = rest.join(", ");
    if let Some(d) = find_doi(&tail) {
        r.set("doi", d);
    } else if let Some(u) = find_url(&tail) {
        r.set("url", u);
    }
    // An article: `J. Name vol (Year)` as one part, then `no. N`,
    // then the pages.
    let journal_part = rest
        .iter()
        .position(|p| p.contains('(') && p.ends_with(')') && year_in(p).is_some());
    if let Some(ji) = journal_part {
        r.genus = Some("article");
        let p = rest[ji];
        let open = p.rfind('(').unwrap_or(p.len());
        let head = p[..open].trim();
        if let Some(y) = year_in(&p[open..]) {
            r.set("year", y);
        }
        let (journal, vol) = match head.rsplit_once(' ') {
            Some((j, v)) if v.chars().all(|c| c.is_ascii_digit()) && !v.is_empty() => (j, Some(v)),
            _ => (head, None),
        };
        r.set("journal", journal);
        if let Some(v) = vol {
            r.set("volume", v);
        }
        let mut cited = Pages::default();
        for p in &rest[ji + 1..] {
            if let Some(n) = p.strip_prefix("no. ") {
                r.set("number", n);
            } else {
                cited.take(p.strip_prefix("pp. ").unwrap_or(p));
            }
        }
        if let Some(pg) = cited.done() {
            r.set("pages", pg);
        }
    } else {
        r.genus = Some("book");
        // `Publisher, City, Year` — the year last, the city before
        // it, the publisher before that; `vol. N` and `2nd ed.`
        // where they stand.
        let mut tail_parts: Vec<&str> = rest.clone();
        if let Some(last) = tail_parts.last()
            && let Some(y) = year_in(last)
            && last.trim().len() == 4
        {
            r.set("year", y);
            tail_parts.pop();
        }
        let mut plain: Vec<&str> = Vec::new();
        for p in tail_parts {
            if let Some(v) = p.strip_prefix("vol. ").or_else(|| p.strip_prefix("Vol. ")) {
                r.set("volume", v);
            } else if p.ends_with(" ed.") || p.ends_with(" ed") {
                r.set("edition", p);
            } else if p.starts_with("Lecture Notes") || p.starts_with("Grad. Texts") {
                r.set("note", p);
            } else {
                plain.push(p);
            }
        }
        match plain.as_slice() {
            [publisher, city] => {
                r.set("publisher", *publisher);
                r.set("address", *city);
            }
            // `Mathematische Werke, Mayer & Müller, Berlin`: the
            // series or collection, then the imprint.
            [series, publisher, city] => {
                r.set("series", *series);
                r.set("publisher", *publisher);
                r.set("address", *city);
            }
            [publisher] => r.set("publisher", *publisher),
            _ => {}
        }
        if r.get("year").is_none()
            && let Some(y) = year_in(body)
        {
            r.set("year", y);
        }
    }
    Some(r)
}

// ---------------------------------------------------------------
// DIN 1505-2 and ISO 690
// ---------------------------------------------------------------

/// One responsible party as a list writes it: an inverted name
/// (`Goethe, Johann Wolfgang von`), a name in one word (`VOLTAIRE`,
/// `Homer`), or a body whose words are capitalised but for the
/// particles between them (`Deutsches Institut für Normung`). A
/// run of prose before a colon or a full stop is none of these.
fn party_like(s: &str) -> bool {
    let s = s.trim();
    if s.is_empty() || s.chars().count() > 80 || s.chars().any(|c| c.is_ascii_digit()) {
        return false;
    }
    if !s.chars().next().is_some_and(char::is_uppercase) {
        return false;
    }
    const PARTICLES: &[&str] = &[
        "von", "van", "de", "der", "den", "des", "du", "la", "le", "für", "und", "zu", "zur", "of",
        "the", "and", "et", "y", "e", "di", "da",
    ];
    let words: Vec<&str> = s
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
        .collect();
    let capitalised = |w: &&str| {
        w.chars().next().is_some_and(char::is_uppercase)
            || PARTICLES.contains(&w.to_lowercase().as_str())
    };
    if s.contains(", ") {
        // Surname, given names: every word a name or a particle.
        return words.len() <= 8 && words.iter().all(capitalised);
    }
    words.len() <= 5 && words.iter().all(capitalised)
}

/// The responsible parties of a heading, several separated by a
/// spaced semicolon, an editor marked `(Hrsg.)` after the name: the
/// names joined by `; `, the mark off, and whether one was marked.
fn parties(heading: &str) -> Option<(String, bool)> {
    let mut names = Vec::new();
    let mut editor = false;
    for part in heading.split(" ; ") {
        let mut name = part.trim();
        for mark in ["(Hrsg.)", "(Hg.)", "(ed.)", "(eds.)", "(dir.)"] {
            if let Some(n) = name.strip_suffix(mark) {
                name = n.trim();
                editor = true;
            }
        }
        if !party_like(name) {
            return None;
        }
        names.push(name.to_string());
    }
    Some((names.join("; "), editor))
}

/// The colon after the responsible party of a DIN 1505-2 entry: the
/// first colon that stands against the word before it and has a
/// space after it. A colon with a space on both sides is another
/// one: it parts a subtitle from its title, and the place from the
/// publisher.
fn din_heading(body: &str) -> Option<(String, bool, &str)> {
    let mut prev = ' ';
    for (i, c) in body.char_indices() {
        if c == ':' && prev != ' ' && body[i + 1..].starts_with(' ') {
            let (names, editor) = parties(&body[..i])?;
            return Some((names, editor, body[i + 1..].trim()));
        }
        prev = c;
    }
    None
}

/// A publisher's name after the initials it opens with (`S.
/// Fischer`, `C. H. Beck`, `J.G. Cotta`): an initial's full stop
/// ends no sentence.
fn after_initials(s: &str) -> &str {
    let mut rest = s;
    loop {
        let mut cs = rest.chars();
        let (Some(a), Some('.')) = (cs.next(), cs.next()) else {
            return rest;
        };
        let tail = &rest[a.len_utf8() + 1..];
        if !a.is_uppercase() || tail.is_empty() {
            return rest;
        }
        rest = tail.strip_prefix(' ').unwrap_or(tail);
    }
}

/// A word a place opens with that is written with a full stop, which
/// ends no sentence and no element: `St` (`St. Gallen`). One list for
/// the two standards that part an entry at full stops. (DIN 1505's
/// reader held the word and ISO 690's did not, so `HOMER. Ilias. St.
/// Gallen: Zollikofer, 1902.` answered the address `Gallen`, the `St`
/// in no field. The review of 2026-12-17, values B10.)
fn place_abbreviation(word: &str) -> bool {
    word == "St"
}

/// The full stop that ends the sentence before the place, in the
/// text before the imprint's colon: the last one that a space
/// follows and that is no part of the place. Inside a place a full
/// stop stands after a word of one small letter (`Frankfurt a. M.`,
/// `Neustadt a. d. Aisch`, `Freiburg i. Br.`), before one (`Berlin
/// [u. a.]`), between two initials (`Washington, D. C.`) and after
/// `St` (`St. Gallen`). Where every full stop reads as the place's,
/// the last one ends the sentence: an entry has a title.
fn place_start(s: &str) -> Option<usize> {
    let one = |w: &str, small: bool| {
        let mut cs = w.chars();
        matches!(
            (cs.next(), cs.next()),
            (Some(c), None) if (small && c.is_lowercase()) || (!small && c.is_uppercase())
        )
    };
    let last = s.rfind(". ")?;
    let mut end = s.len();
    while let Some(j) = s[..end].rfind(". ") {
        let before = s[..j]
            .rsplit(|c: char| c.is_whitespace() || matches!(c, '[' | '('))
            .next()
            .unwrap_or("");
        let after = s[j + 2..]
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_end_matches([']', ')']);
        let abbreviated = after.strip_suffix('.');
        let inside = one(before, true)
            || abbreviated.is_some_and(|w| one(w, true))
            || (one(before, false) && abbreviated.is_some_and(|w| one(w, false)))
            || place_abbreviation(before);
        if !inside {
            return Some(j);
        }
        end = j;
    }
    Some(last)
}

/// `Place : Publisher, Year` at the end of `s`: the last spaced
/// colon that a publisher, a comma and a year follow, the place the
/// words between it and the sentence before. Answers the text
/// before the imprint, the three parts, and what follows the year.
fn spaced_imprint(s: &str) -> Option<(&str, &str, &str, String, &str)> {
    let mut at = s.len();
    while let Some(i) = s[..at].rfind(" : ") {
        at = i;
        let after = &s[i + 3..];
        let Some((y, year)) = imprint_year(after) else {
            continue;
        };
        let publisher = after[..y].trim().trim_end_matches(',').trim();
        if publisher.is_empty()
            || after_initials(publisher).contains(". ")
            || !after[..y].contains(',')
        {
            continue;
        }
        let (before, place) = match place_start(&s[..i]) {
            Some(j) => (&s[..j], s[j + 2..i].trim()),
            None => ("", s[..i].trim()),
        };
        if place.is_empty()
            || place.split_whitespace().count() > 5
            || !place.chars().next().is_some_and(char::is_uppercase)
        {
            continue;
        }
        return Some((before, place, publisher, year, &after[y + 4..]));
    }
    None
}

/// The pages after `S.`, `pp.` or `p.`.
fn pages_after(s: &str, words: &[&str]) -> Option<String> {
    for w in words {
        let mut from = 0;
        while let Some(i) = s[from..].find(w) {
            let at = from + i;
            from = at + w.len();
            // the word stands alone: not the end of another word
            if s[..at]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric)
            {
                continue;
            }
            if let Some(p) = leading_spans(&s[at + w.len()..]) {
                return Some(p);
            }
        }
    }
    None
}

/// The number after `Nr.`, `no.`, `vol.`, `Bd.` or `n°`.
fn number_after(s: &str, words: &[&str]) -> Option<String> {
    for w in words {
        let mut from = 0;
        while let Some(i) = s[from..].find(w) {
            let at = from + i;
            from = at + w.len();
            if s[..at]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric)
            {
                continue;
            }
            let run: String = s[at + w.len()..]
                .trim_start()
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '/' || *c == '–' || *c == '-')
                .collect();
            if run.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                return Some(run);
            }
        }
    }
    None
}

/// The ISBN after its word, and the text before the dash (or the
/// full stop) that introduces it.
fn split_isbn(s: &str) -> (&str, Option<String>) {
    let Some(i) = s.find("ISBN") else {
        return (s, None);
    };
    let number: String = s[i + 4..]
        .trim_start_matches([' ', ':'])
        .chars()
        .take_while(|c| c.is_ascii_digit() || matches!(c, '-' | '–' | 'X' | 'x' | ' '))
        .collect();
    let number = number.trim().replace('–', "-");
    let before = s[..i].trim_end().trim_end_matches(['–', '-']).trim_end();
    (before, (!number.is_empty()).then_some(number))
}

/// The words that mark a thesis, under both standards.
const THESIS_WORDS: &[&str] = &[
    "diss",
    "dissertation",
    "habil.-schr",
    "thesis",
    "thèse",
    "mémoire",
];

fn names_thesis(s: &str) -> bool {
    s.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')' | '['))
        .map(|w| w.trim_end_matches(['.', ']']).to_lowercase())
        .any(|w| THESIS_WORDS.contains(&w.as_str()))
}

/// The edition is the element that ends in one of these words.
const EDITION_ENDS: &[&str] = &["ed", "edition", "Aufl", "Auflage", "éd", "édition"];

fn is_edition(element: &str) -> bool {
    let e = element.trim().trim_end_matches('.');
    EDITION_ENDS.iter().any(|w| {
        e.strip_suffix(w)
            .is_some_and(|head| !head.chars().next_back().is_some_and(char::is_alphanumeric))
    })
}

/// A title with its edition after it (`Faust. 2. Aufl`): the two
/// apart. The edition opens at a number where it has one (`2.
/// Aufl`, `3., überarb. Aufl`), else it is the last sentence.
fn split_edition(s: &str) -> (&str, Option<&str>) {
    if !is_edition(s) {
        return (s, None);
    }
    let mut cut = None;
    for (i, _) in s.match_indices(". ") {
        let tail = &s[i + 2..];
        if tail.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            cut = Some(i);
            break;
        }
    }
    let cut = cut.or_else(|| s.rfind(". "));
    match cut {
        Some(i) => (&s[..i], Some(s[i + 2..].trim())),
        None => (s, None),
    }
}

/// The address after the word `URL`, and the text before it (and
/// before the dash that introduces it).
fn split_url_word(s: &str) -> (&str, Option<String>) {
    let mut from = 0;
    while let Some(i) = s[from..].find("URL") {
        let at = from + i;
        from = at + 3;
        let alone = !s[..at]
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric);
        let after = s[at + 3..].trim_start_matches(':');
        if !alone || !after.starts_with(' ') {
            continue;
        }
        let address: String = after
            .trim_start()
            .chars()
            .take_while(|c| !c.is_whitespace())
            .collect();
        let address = address.trim_end_matches(['.', ',', ';']).to_string();
        if address.is_empty() {
            continue;
        }
        let before = s[..at].trim_end().trim_end_matches(['–', '-']).trim_end();
        return (before, Some(address));
    }
    (s, None)
}

fn din1505(body: &str) -> Option<Reference> {
    // Acceptance: the colon after the responsible party, and a year.
    let (names, editor, rest) = din_heading(body)?;
    entry_year(rest)?;
    let mut r = Reference::default();
    r.set("author", names);
    if let Some(d) = find_doi(rest) {
        r.set("doi", d);
    }
    // The address online follows the word URL. No date of access
    // is read.
    let (rest, url) = split_url_word(rest);
    if let Some(u) = url {
        r.set("url", u);
    }
    let (rest, isbn) = split_isbn(rest);
    if let Some(n) = isbn {
        r.set("isbn", n);
    }
    let rest = rest.trim().trim_end_matches('.').trim();
    // `Title. In: host`
    let host = rest
        .find(". In: ")
        .map(|i| (&rest[..i], &rest[i + 6..]))
        .or_else(|| rest.strip_prefix("In: ").map(|h| ("", h)));
    if let Some((title, host)) = host {
        r.set("title", title);
        // A journal: its volume, then the year in parentheses.
        let journal = host.find('(').and_then(|open| {
            let close = host[open..].find(')')? + open;
            // (a span of years gives its first, `44 (1936/37)`: the
            // parenthesis had to hold four characters, and a span
            // made the article a contribution with a cut host;
            // lang's finding R3 of 2026-12-08)
            let year = journal_year(host[open + 1..close].trim())?;
            let (name, volume) = host[..open].trim().rsplit_once(' ')?;
            (volume.chars().all(|c| c.is_ascii_digit()) && !name.is_empty())
                .then(|| (name, volume, year, &host[close + 1..]))
        });
        if let Some((name, volume, year, tail)) = journal {
            r.genus = Some("article");
            r.set("journal", name);
            r.set("volume", volume);
            r.set("year", year);
            if let Some(n) = number_after(tail, &["Nr."]) {
                r.set("number", n);
            }
            if let Some(p) = pages_after(tail, &["S."]) {
                r.set("pages", p);
            }
        } else {
            // A book: of the host only the title after its editor
            // is kept, as the book's title, and its imprint.
            r.genus = Some("incollection");
            let host = match din_heading(host) {
                Some((_, _, after)) => after,
                None => host,
            };
            match spaced_imprint(host) {
                Some((book, place, publisher, year, tail)) => {
                    let (book, edition) = split_edition(book);
                    r.set("booktitle", book);
                    if let Some(e) = edition {
                        r.set("edition", e);
                    }
                    r.set("address", place);
                    r.set("publisher", publisher);
                    r.set("year", year);
                    if let Some(p) = pages_after(tail, &["S."]) {
                        r.set("pages", p);
                    }
                }
                None => {
                    r.set("booktitle", host.split(". ").next().unwrap_or(host));
                    if let Some(y) = entry_year(host) {
                        r.set("year", y);
                    }
                    if let Some(p) = pages_after(host, &["S."]) {
                        r.set("pages", p);
                    }
                }
            }
        }
        return Some(r);
    }
    let thesis = names_thesis(rest);
    // An editor named in the heading is the entry's author and its
    // genus the collection.
    r.genus = Some(if thesis {
        "thesis"
    } else if editor {
        "collection"
    } else {
        "book"
    });
    match spaced_imprint(rest) {
        Some((title, place, publisher, year, tail)) => {
            let (title, edition) = split_edition(title);
            r.set("title", title);
            if let Some(e) = edition {
                r.set("edition", e);
            }
            r.set("address", place);
            r.set("publisher", publisher);
            r.set("year", year);
            // The series, in parentheses after the year.
            if let Some(series) = tail
                .trim_start()
                .strip_prefix('(')
                .and_then(|t| t.split_once(')'))
                .map(|(s, _)| s)
            {
                r.set("series", series);
            }
        }
        None => {
            // A thesis: of its line, the place before the
            // institution is the address.
            let (before, line) = match rest.rfind(". ") {
                Some(i) => (&rest[..i], &rest[i + 2..]),
                None => (rest, ""),
            };
            if thesis && names_thesis(line) {
                let (title, edition) = split_edition(before);
                r.set("title", title);
                if let Some(e) = edition {
                    r.set("edition", e);
                }
                if let Some((place, _)) = line.split_once(',')
                    && place.chars().next().is_some_and(char::is_uppercase)
                    && !place.chars().any(|c| c.is_ascii_digit())
                    && !names_thesis(place)
                {
                    r.set("address", place);
                }
            } else {
                r.set("title", rest.split(". ").next().unwrap_or(rest));
            }
            if let Some(y) = entry_year(rest) {
                r.set("year", y);
            }
        }
    }
    r.get("title")?;
    Some(r)
}

/// The year a journal's parenthesis holds under DIN 1505-2: a year
/// alone, or the first of a span of years (`1936/37`, `1936-1937`).
fn journal_year(inner: &str) -> Option<&str> {
    let year = inner.get(..4)?;
    if !year.chars().all(|c| c.is_ascii_digit()) || year_in(year).is_none() {
        return None;
    }
    match inner[4..].strip_prefix(['/', '-', '–']) {
        None => inner.len() == 4,
        Some(more) => matches!(more.len(), 2 | 4) && more.chars().all(|c| c.is_ascii_digit()),
    }
    .then_some(year)
}

/// The number of an element that is a volume's designation and
/// nothing else, `Vol. 1`, `Bd. 2`.
fn volume_alone(element: &str) -> Option<&str> {
    let (word, number) = element.trim().split_once(' ')?;
    let number = number.trim();
    (ISO_VOLUME.iter().any(|w| w.eq_ignore_ascii_case(word))
        && !number.is_empty()
        && number.chars().all(|c| c.is_ascii_digit()))
    .then_some(number)
}

/// The elements of an ISO 690 entry: each ends in a full stop.
/// Brackets and parentheses hold theirs, an initial and the
/// abbreviations of the three editions do not end an element, and
/// neither does the full stop inside an address.
fn iso_elements(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = s.chars().collect();
    let mut depth = 0i32;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        cur.push(c);
        if c == '.' && depth <= 0 && chars.get(i + 1) == Some(&' ') {
            let word: String = cur
                .trim_end_matches('.')
                .rsplit(|c: char| c.is_whitespace() || c == '(')
                .next()
                .unwrap_or("")
                .to_string();
            // (an initial is a letter: a digit alone, `Vol. 1.`,
            // ends its element; lang's finding R4 of 2026-12-08)
            let abbr = (word.chars().count() == 1 && word.chars().all(char::is_alphabetic))
                || matches!(
                    word.to_lowercase().as_str(),
                    "vol" | "bd" | "no" | "nr" | "pp" | "eds" | "hrsg" | "dir" | "al"
                )
                || place_abbreviation(&word);
            if !abbr {
                out.push(cur.trim().trim_end_matches('.').trim().to_string());
                cur.clear();
                i += 2;
                continue;
            }
        }
        i += 1;
    }
    let tail = cur.trim().trim_end_matches('.').trim().to_string();
    if !tail.is_empty() {
        out.push(tail);
    }
    // An edition's abbreviation ended an element inside it (`3.,
    // überarb. Aufl`): the two are one element.
    let mut merged: Vec<String> = Vec::new();
    for element in out {
        match merged.last_mut() {
            Some(prev)
                if is_edition(&element)
                    && !is_edition(prev)
                    && !prev.contains(':')
                    && prev.chars().next().is_some_and(|c| c.is_ascii_digit()) =>
            {
                prev.push_str(". ");
                prev.push_str(&element);
            }
            _ => merged.push(element),
        }
    }
    merged
}

/// The words of ISO 690's three editions before a number, before
/// pages, before the date a resource was seen and before its
/// address.
const ISO_VOLUME: &[&str] = &["vol.", "Bd."];
const ISO_NUMBER: &[&str] = &["no.", "Nr.", "n°"];
const ISO_PAGES: &[&str] = &["pp.", "S.", "p."];
const ISO_SEEN: &[&str] = &["viewed ", "Zugriff am: ", "Zugriff am ", "consulté le "];
const ISO_AVAILABLE: &[&str] = &[
    "Available from:",
    "Verfügbar unter:",
    "Disponible à l'adresse :",
    "Disponible à l'adresse:",
    // the apostrophe as French pages print it (U+2019)
    "Disponible à l\u{2019}adresse :",
    "Disponible à l\u{2019}adresse:",
];

fn iso690(body: &str) -> Option<Reference> {
    // Acceptance: the full stop after the responsible party, and a
    // year.
    entry_year(body)?;
    let mut r = Reference::default();
    // The address after the availability words, and the date seen
    // in its brackets, wherever they stand. The date is no year.
    let mut text = body.to_string();
    for words in ISO_AVAILABLE {
        if let Some(i) = text.find(words) {
            let address = text[i + words.len()..].trim();
            let end = address.find(char::is_whitespace).unwrap_or(address.len());
            r.set("url", address[..end].trim_end_matches(['.', ',', ';']));
            text.truncate(i);
            break;
        }
    }
    'seen: for words in ISO_SEEN {
        let mut from = 0;
        while let Some(i) = text[from..].find('[') {
            let open = from + i;
            from = open + 1;
            let Some(close) = text[open..].find(']').map(|c| c + open) else {
                break;
            };
            if let Some(date) = text[open + 1..close].strip_prefix(words) {
                r.set("urldate", date);
                text.replace_range(open..=close, "");
                break 'seen;
            }
        }
    }
    let elements = iso_elements(text.trim());
    let (names, _editor) = parties(elements.first()?)?;
    if elements.len() < 2 {
        return None;
    }
    r.set("author", names);
    // The title, the medium in brackets after it.
    let title = elements[1].trim();
    match title.strip_suffix(']').and_then(|t| t.rsplit_once('[')) {
        Some((t, medium)) if !t.trim().is_empty() => {
            r.set("title", t);
            r.set("medium", medium);
        }
        _ => r.set("title", title),
    }
    r.get("title")?;
    r.genus = Some("book");
    // The elements no rule has claimed yet: a host's party and
    // title, a serial's title, the series.
    let mut open: Vec<&str> = Vec::new();
    // Where the host after In begins among them.
    let mut host: Option<usize> = None;
    let mut imprint = false;
    let mut article = false;
    for element in elements.iter().skip(2) {
        let element = element.as_str();
        let in_host = ["In: ", "In ", "Dans : ", "Dans: ", "Dans "]
            .iter()
            .find_map(|w| element.strip_prefix(w));
        if host.is_none()
            && let Some(first) = in_host
        {
            host = Some(open.len());
            open.push(first.trim());
            continue;
        }
        if let Some(rest) = element.strip_prefix("ISBN") {
            r.set("isbn", rest.trim_start_matches([' ', ':']).trim());
            continue;
        }
        if element.starts_with("ISSN") {
            continue;
        }
        if is_edition(element) {
            r.set("edition", element);
            continue;
        }
        // The place and the publisher with the year, the colon with
        // or without a space before it.
        let parted = element
            .split_once(" : ")
            .or_else(|| element.split_once(": "));
        if !imprint
            && let Some((place, publisher_year)) = parted
            && let Some((y, year)) = imprint_year(publisher_year)
            && publisher_year[..y].contains(',')
        {
            imprint = true;
            r.set("address", place);
            r.set(
                "publisher",
                publisher_year[..y].trim().trim_end_matches(','),
            );
            r.set("year", year);
            if let Some(p) = pages_after(&publisher_year[y..], ISO_PAGES) {
                r.set("pages", p);
            }
            continue;
        }
        // The numbering of a serial: a date with a volume, an issue
        // or pages. The element before it is the serial's title,
        // with In before it or without.
        let volume = number_after(element, ISO_VOLUME);
        let number = number_after(element, ISO_NUMBER);
        let pages = pages_after(element, ISO_PAGES);
        if !imprint
            && !article
            && let Some(year) = first_year(element)
            && (volume.is_some() || number.is_some() || pages.is_some())
            && open.len() > host.unwrap_or(0)
        {
            // The serial's title is what stands between the
            // article's title, or the host's In, and the numbering:
            // a full stop inside it (`St. Bartholomew's Hospital
            // Journal`, `J. Reine Angew. Math.`) ended an element,
            // and the part before it reached no field (0.77.0 too;
            // lang's finding R1 of 2026-12-08).
            let serial = open.split_off(host.unwrap_or(0)).join(". ");
            article = true;
            r.genus = Some("article");
            r.set("journal", serial);
            r.set("year", year);
            if let Some(v) = volume {
                r.set("volume", v);
            }
            if let Some(n) = number {
                r.set("number", n);
            }
            if let Some(p) = pages {
                r.set("pages", p);
            }
            continue;
        }
        // A volume's designation alone, before the imprint or
        // after it: the volume of a work in several.
        if !article && let Some(v) = volume_alone(element) {
            r.set("volume", v);
            continue;
        }
        // The series: an element after the imprint.
        if imprint && r.get("series").is_none() {
            r.set("series", element);
            continue;
        }
        open.push(element);
    }
    if !article {
        if let Some(at) = host {
            // A host after In marks a contribution. Its own
            // responsible party stands before its title.
            let title = match &open[at..] {
                [party, title, ..] if parties(party).is_some() => Some(*title),
                [title, ..] => Some(*title),
                [] => None,
            };
            if let Some(title) = title {
                r.genus = Some("incollection");
                r.set("booktitle", title);
            }
        } else if elements.iter().skip(1).any(|e| names_thesis(e)) {
            r.genus = Some("thesis");
        }
    }
    if r.get("year").is_none() {
        r.set("year", entry_year(&text)?);
    }
    Some(r)
}

// ---------------------------------------------------------------
// citations in prose
// ---------------------------------------------------------------

/// A citation found in prose: the entry it names (a list number,
/// or a responsible party with a year) and the pinpoint after
/// the comma, with its byte span in the text.
#[derive(Debug, Clone, PartialEq)]
pub struct Citation {
    pub lo: usize,
    pub hi: usize,
    pub key: CitationKey,
    pub locator: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CitationKey {
    Number(String),
    AuthorYear { party: String, year: String },
}

/// The citations in `text`: bracketed numbers (`[12]`, `[12–14]`,
/// `[3, 7]`, `[12, с. 45]`, `[12, p. 45]`) and author-year
/// parentheses (`(Иванов, 2019)`, `(Smith 2019, 45)`, `(王, 2015)`,
/// with `и др.` / `et al.` / `等`).
pub fn citations(text: &str) -> Vec<Citation> {
    let mut out = Vec::new();
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'[' || c == b'(' {
            let close = if c == b'[' { b']' } else { b')' };
            let Some(end) = b[i..].iter().position(|&x| x == close) else {
                i += 1;
                continue;
            };
            let inner = &text[i + 1..i + end];
            let found = if c == b'[' {
                bracket_citations(inner, i, i + end + 1)
            } else {
                author_year_citation(inner, i, i + end + 1)
                    .into_iter()
                    .collect()
            };
            out.extend(found);
            i += end + 1;
            continue;
        }
        i += 1;
    }
    out
}

fn bracket_citations(inner: &str, lo: usize, hi: usize) -> Vec<Citation> {
    let inner = inner.trim();
    if inner.is_empty() || !inner.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return Vec::new();
    }
    // `12, с. 45` — a pinpoint after the comma; `3, 7` — two
    // entries; `12–14` — a range of entries.
    let mut out = Vec::new();
    let mut locator: Option<String> = None;
    let mut numbers: Vec<String> = Vec::new();
    for part in inner.split([',', ';']) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if part.chars().all(|c| c.is_ascii_digit()) {
            numbers.push(part.to_string());
        } else if let Some((a, b)) = part.split_once(['–', '-'])
            && a.chars().all(|c| c.is_ascii_digit())
            && b.chars().all(|c| c.is_ascii_digit())
            && let (Ok(x), Ok(y)) = (a.parse::<u32>(), b.parse::<u32>())
            && x <= y
            && y - x < 50
        {
            for n in x..=y {
                numbers.push(n.to_string());
            }
        } else if !numbers.is_empty() {
            locator = Some(part.to_string());
        } else {
            return Vec::new();
        }
    }
    for n in numbers {
        out.push(Citation {
            lo,
            hi,
            key: CitationKey::Number(n),
            locator: locator.clone(),
        });
    }
    out
}

fn author_year_citation(inner: &str, lo: usize, hi: usize) -> Option<Citation> {
    let inner = inner.trim();
    // The year: the first four-digit token; before it the party,
    // after it (past a comma) the pinpoint.
    let year_at = inner
        .char_indices()
        .find(|(i, c)| {
            c.is_ascii_digit()
                && inner[*i..].len() >= 4
                && inner[*i..*i + 4].chars().all(|c| c.is_ascii_digit())
        })?
        .0;
    let year = &inner[year_at..year_at + 4];
    if year_in(year).is_none() {
        return None;
    }
    let party = inner[..year_at].trim().trim_end_matches([',', ' ']).trim();
    if party.is_empty() || party.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let party = party
        .chars()
        .next()
        .is_some_and(|c| c.is_alphabetic())
        .then_some(party)?;
    let after = inner[year_at + 4..].trim();
    let locator = after
        .strip_prefix(',')
        .or_else(|| after.strip_prefix(':'))
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty());
    Some(Citation {
        lo,
        hi,
        key: CitationKey::AuthorYear {
            party: party.to_string(),
            year: year.to_string(),
        },
        locator,
    })
}

/// Match an author-year citation against the entries: the first
/// whose responsible party begins with the party's surname (the
/// `и др.` / `et al.` / `等` dropped) and whose year agrees.
pub fn resolve_author_year<'a>(
    party: &str,
    year: &str,
    entries: &'a [(String, Option<String>, Option<String>)],
) -> Option<&'a str> {
    let surname = party
        .split([',', ' '])
        .next()
        .unwrap_or(party)
        .trim_end_matches("等")
        .to_lowercase();
    entries
        .iter()
        .find(|(_, author, y)| {
            y.as_deref() == Some(year)
                && author
                    .as_deref()
                    .is_some_and(|a| a.to_lowercase().starts_with(&surname))
        })
        .map(|(onym, _, _)| onym.as_str())
}

/// The field census for the record a command answers: an alias
/// map so `:author` and `:auctor` meet.
pub fn alias_map() -> HashMap<&'static str, &'static str> {
    let mut m = HashMap::new();
    for k in [
        "author",
        "title",
        "year",
        "journal",
        "booktitle",
        "series",
        "volume",
        "number",
        "pages",
        "publisher",
        "address",
        "edition",
        "institution",
        "medium",
        "url",
        "doi",
        "isbn",
        "urldate",
        "note",
    ] {
        m.insert(campus(k), k);
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(standard: &str, text: &str) -> Vec<(&'static str, String)> {
        parse(standard, text).unwrap().expect("a reference").fields
    }

    fn get<'a>(f: &'a [(&'static str, String)], k: &str) -> Option<&'a str> {
        f.iter().find(|(kk, _)| *kk == k).map(|(_, v)| v.as_str())
    }

    #[test]
    fn gost_book_and_article() {
        let book = "12. Гиббон, Э. История упадка и разрушения Римской империи : в 7 т. / Э. Гиббон ; пер. с англ. В. Н. Неведомского. – Москва : Терра, 1997. – Т. 1. – 624 с. – ISBN 5-300-00993-7. – Текст : непосредственный.";
        let r = parse("gost", book).unwrap().unwrap();
        assert_eq!(r.label.as_deref(), Some("12"));
        assert_eq!(r.genus, Some("book"));
        let f = &r.fields;
        assert_eq!(get(f, "author"), Some("Гиббон, Э."));
        let r71 = parse(
            "gost",
            "Пушкин А. С. Капитанская дочка. М.: Наука, 1964. 285 с.",
        )
        .unwrap()
        .unwrap();
        assert_eq!(r71.get("author"), Some("Пушкин А. С."));
        assert_eq!(r71.get("title"), Some("Капитанская дочка"));
        assert_eq!(r71.get("address"), Some("М."));
        assert_eq!(r71.get("publisher"), Some("Наука"));
        assert_eq!(r71.get("year"), Some("1964"));
        assert_eq!(r71.get("pages"), Some("285"));
        let two = parse("gost", "Томашевский, Б. В. Писатель и книга : очерк текстологии / Б. В. Томашевский. – Москва : Искусство, 1959. – 280 с.").unwrap().unwrap();
        assert_eq!(two.get("author"), Some("Томашевский, Б. В."));
        assert_eq!(
            two.get("title"),
            Some("Писатель и книга : очерк текстологии")
        );
        assert_eq!(
            get(f, "title"),
            Some("История упадка и разрушения Римской империи : в 7 т.")
        );
        assert_eq!(get(f, "address"), Some("Москва"));
        assert_eq!(get(f, "publisher"), Some("Терра"));
        assert_eq!(get(f, "year"), Some("1997"));
        assert_eq!(get(f, "volume"), Some("1"));
        assert_eq!(get(f, "pages"), Some("624"));
        assert_eq!(get(f, "isbn"), Some("5-300-00993-7"));
        assert_eq!(get(f, "medium"), Some("непосредственный"));
        let article = "Иванов, И. И. Геродот и его источники / И. И. Иванов // Вестник древней истории. – 2019. – Т. 79, № 3. – С. 45–52. – DOI 10.1000/vdi.2019.3.45. – URL: https://example.org/vdi/45 (дата обращения: 12.03.2020).";
        let r = parse("gost", article).unwrap().unwrap();
        assert_eq!(r.genus, Some("article"));
        let f = &r.fields;
        assert_eq!(get(f, "journal"), Some("Вестник древней истории"));
        assert_eq!(get(f, "year"), Some("2019"));
        assert_eq!(get(f, "volume"), Some("79"));
        assert_eq!(get(f, "number"), Some("3"));
        assert_eq!(get(f, "pages"), Some("45–52"));
        assert_eq!(get(f, "doi"), Some("10.1000/vdi.2019.3.45"));
        assert_eq!(get(f, "url"), Some("https://example.org/vdi/45"));
        assert_eq!(get(f, "urldate"), Some("12.03.2020"));
        assert!(
            parse("gost", "Просто фраза без структуры")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn gb7714_book_article_and_online() {
        let f = fields(
            "gb7714",
            "[1] 司马迁. 史记[M]. 北京: 中华书局, 1959: 100-120.",
        );
        assert_eq!(get(&f, "author"), Some("司马迁"));
        assert_eq!(get(&f, "title"), Some("史记"));
        assert_eq!(get(&f, "address"), Some("北京"));
        assert_eq!(get(&f, "publisher"), Some("中华书局"));
        assert_eq!(get(&f, "year"), Some("1959"));
        assert_eq!(get(&f, "pages"), Some("100–120"));
        let r = parse(
            "gb7714",
            "王明, 李华. 《论语》成书考[J]. 文史哲, 2015, 10(3): 12-15.",
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.genus, Some("article"));
        assert_eq!(r.get("journal"), Some("文史哲"));
        assert_eq!(r.get("year"), Some("2015"));
        assert_eq!(r.get("volume"), Some("10"));
        assert_eq!(r.get("number"), Some("3"));
        assert_eq!(r.get("pages"), Some("12–15"));
        let r = parse("gb7714", "[3] 中国国家图书馆. 古籍数字化[EB/OL]. (2015-01-02)[2016-03-04]. http://www.nlc.cn/gu.").unwrap().unwrap();
        assert_eq!(r.label.as_deref(), Some("3"));
        assert_eq!(r.genus, Some("online"));
        assert_eq!(r.get("medium"), Some("OL"));
        assert_eq!(r.get("year"), Some("2015"));
        assert_eq!(r.get("urldate"), Some("2016-03-04"));
        assert_eq!(r.get("url"), Some("http://www.nlc.cn/gu"));
        assert!(
            parse("gb7714", "一段没有类型标识的文字。")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn cmos_book_article_and_chapter() {
        let r = parse(
            "cmos",
            "Alighieri, Dante. La divina commedia. Vol. 1. Rome: Fulgoni, 1791.",
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.genus, Some("book"));
        assert_eq!(r.get("author"), Some("Alighieri, Dante"));
        assert_eq!(r.get("title"), Some("La divina commedia"));
        assert_eq!(r.get("volume"), Some("1"));
        assert_eq!(r.get("address"), Some("Rome"));
        assert_eq!(r.get("publisher"), Some("Fulgoni"));
        assert_eq!(r.get("year"), Some("1791"));
        // The user's pick of 2026-12-03 for the reference lists'
        // third entry: a book, with its subtitle after a comma.
        let r = parse(
            "cmos",
            "Rousseau, Jean-Jacques. Émile, ou De l'éducation. La Haye: Jean Néaulme, 1762.",
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.genus, Some("book"));
        assert_eq!(r.get("author"), Some("Rousseau, Jean-Jacques"));
        assert_eq!(r.get("title"), Some("Émile, ou De l'éducation"));
        assert_eq!(r.get("address"), Some("La Haye"));
        assert_eq!(r.get("publisher"), Some("Jean Néaulme"));
        assert_eq!(r.get("year"), Some("1762"));
        // An article with its volume, number and pages: the one
        // real article of the composed paper on the novel.
        let r = parse("cmos", "Conrad, Joseph. \"The Heart of Darkness.\" Blackwood's Edinburgh Magazine 165, no. 1000 (1899): 193–220.")
            .unwrap()
            .unwrap();
        assert_eq!(r.genus, Some("article"));
        assert_eq!(r.get("author"), Some("Conrad, Joseph"));
        assert_eq!(r.get("title"), Some("The Heart of Darkness"));
        assert_eq!(r.get("journal"), Some("Blackwood's Edinburgh Magazine"));
        assert_eq!(r.get("volume"), Some("165"));
        assert_eq!(r.get("number"), Some("1000"));
        assert_eq!(r.get("year"), Some("1899"));
        assert_eq!(r.get("pages"), Some("193–220"));
        assert_eq!(r.get("doi"), None);
        // The address of a DOI after an article. No entry of the
        // published lists carries one, so this is the invented piece
        // of the din1505 and iso690 tests below.
        let r = parse("cmos", "Müller, Hans. \"Herodotus and His Sources.\" Journal of Ancient History 79, no. 3 (2019): 45–52. https://doi.org/10.1000/jah.2019.3.45.")
            .unwrap()
            .unwrap();
        assert_eq!(r.genus, Some("article"));
        assert_eq!(r.get("pages"), Some("45–52"));
        assert_eq!(r.get("doi"), Some("10.1000/jah.2019.3.45"));
        let r = parse("cmos", "Johnson, Samuel. \"The Life of Milton.\" In The Lives of the Most Eminent English Poets, 101–159. London: Bathurst, 1781.").unwrap().unwrap();
        assert_eq!(r.genus, Some("incollection"));
        assert_eq!(
            r.get("booktitle"),
            Some("The Lives of the Most Eminent English Poets")
        );
        assert_eq!(r.get("pages"), Some("101–159"));
        // An AMS entry is no Chicago one: the initial opens it.
        assert!(parse("cmos", "G. Cantor, Über eine Eigenschaft des Inbegriffes aller reellen algebraischen Zahlen, J. Reine Angew. Math. 77 (1874), 258–262.").unwrap().is_none());
        let r = parse("cmos", "Herodotus. The Histories. Translated by A. D. Godley. Cambridge, MA: Harvard University Press, 1920.").unwrap().unwrap();
        assert_eq!(r.get("author"), Some("Herodotus"));
        assert_eq!(r.get("title"), Some("The Histories"));
        assert_eq!(r.get("publisher"), Some("Harvard University Press"));
        assert_eq!(r.get("year"), Some("1920"));
    }

    #[test]
    fn ams_book_and_article() {
        let r = parse(
            "ams",
            "1. D. Alighieri, La divina commedia, Fulgoni, Rome, 1791.",
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.label.as_deref(), Some("1"));
        assert_eq!(r.genus, Some("book"));
        assert_eq!(r.get("author"), Some("D. Alighieri"));
        assert_eq!(r.get("title"), Some("La divina commedia"));
        assert_eq!(r.get("publisher"), Some("Fulgoni"));
        assert_eq!(r.get("address"), Some("Rome"));
        assert_eq!(r.get("year"), Some("1791"));
        let r = parse("ams", "G. Cantor and R. Dedekind, On a property of the collection of all real algebraic numbers, J. Reine Angew. Math. 77 (1874), no. 2, 258–262.").unwrap().unwrap();
        assert_eq!(r.genus, Some("article"));
        assert_eq!(r.get("author"), Some("G. Cantor and R. Dedekind"));
        assert_eq!(r.get("journal"), Some("J. Reine Angew. Math."));
        assert_eq!(r.get("volume"), Some("77"));
        assert_eq!(r.get("year"), Some("1874"));
        assert_eq!(r.get("number"), Some("2"));
        assert_eq!(r.get("pages"), Some("258–262"));
        // A Chicago entry is no AMS one: no initials open it.
        assert!(
            parse(
                "ams",
                "Alighieri, Dante. La divina commedia. Vol. 1. Rome: Fulgoni, 1791."
            )
            .unwrap()
            .is_none()
        );
    }

    /// DIN 1505-2 (Readings draft 19): the colon after the
    /// responsible party and a year make an entry.
    #[test]
    fn din1505_book_article_and_contribution() {
        // the Readings' own example
        let r = parse(
            "din1505",
            "Goethe, Johann Wolfgang von: Faust. Tübingen : Cotta, 1808",
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.genus, Some("book"));
        assert_eq!(r.get("author"), Some("Goethe, Johann Wolfgang von"));
        assert_eq!(r.get("title"), Some("Faust"));
        assert_eq!(r.get("address"), Some("Tübingen"));
        assert_eq!(r.get("publisher"), Some("Cotta"));
        assert_eq!(r.get("year"), Some("1808"));
        // a number, two parties parted by a spaced semicolon, an
        // editor's mark, a subtitle, the series and the ISBN
        let r = parse(
            "din1505",
            "[7] Müller, Hans ; Schmidt, Anna (Hrsg.): Herodot und seine Quellen : eine Einführung. Berlin : Beispielverlag, 2019 (Studien zur alten Geschichte). – ISBN 978-3-16-148410-0",
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.label.as_deref(), Some("7"));
        // an editor named in the heading: the author, of a collection
        assert_eq!(r.genus, Some("collection"));
        assert_eq!(r.get("author"), Some("Müller, Hans; Schmidt, Anna"));
        assert_eq!(
            r.get("title"),
            Some("Herodot und seine Quellen : eine Einführung")
        );
        assert_eq!(r.get("address"), Some("Berlin"));
        assert_eq!(r.get("publisher"), Some("Beispielverlag"));
        assert_eq!(r.get("year"), Some("2019"));
        assert_eq!(r.get("series"), Some("Studien zur alten Geschichte"));
        assert_eq!(r.get("isbn"), Some("978-3-16-148410-0"));
        // an article: the volume, the year in parentheses, the
        // number after Nr., the pages after S.
        let r = parse(
            "din1505",
            "Müller, Hans: Herodot und seine Quellen. In: Zeitschrift für alte Geschichte 79 (2019), Nr. 3, S. 45-52",
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.genus, Some("article"));
        assert_eq!(r.get("title"), Some("Herodot und seine Quellen"));
        assert_eq!(r.get("journal"), Some("Zeitschrift für alte Geschichte"));
        assert_eq!(r.get("volume"), Some("79"));
        assert_eq!(r.get("year"), Some("2019"));
        assert_eq!(r.get("number"), Some("3"));
        assert_eq!(r.get("pages"), Some("45–52"));
        // a contribution: the host is a book with its own heading
        let r = parse(
            "din1505",
            "Schmidt, Anna: Die Perserkriege. In: Müller, Hans (Hrsg.): Herodot und seine Quellen. Berlin : Beispielverlag, 2019, S. 101–159",
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.genus, Some("incollection"));
        assert_eq!(r.get("author"), Some("Schmidt, Anna"));
        assert_eq!(r.get("title"), Some("Die Perserkriege"));
        assert_eq!(r.get("booktitle"), Some("Herodot und seine Quellen"));
        assert_eq!(r.get("address"), Some("Berlin"));
        assert_eq!(r.get("publisher"), Some("Beispielverlag"));
        assert_eq!(r.get("year"), Some("2019"));
        assert_eq!(r.get("pages"), Some("101–159"));
        // Diss. marks the thesis, and of its line the place before
        // the institution is the address
        let r = parse(
            "din1505",
            "Schmidt, Anna: Herodots Quellen. Hamburg, Univ., Diss., 2019",
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.genus, Some("thesis"));
        assert_eq!(r.get("title"), Some("Herodots Quellen"));
        assert_eq!(r.get("address"), Some("Hamburg"));
        assert_eq!(r.get("year"), Some("2019"));
        assert_eq!(r.get("publisher"), None);
        // the edition is the element that ends in Aufl.
        for (text, edition) in [
            (
                "Müller, Hans: Herodot und seine Quellen. 2. Aufl. Berlin : Beispielverlag, 2019",
                "2. Aufl",
            ),
            (
                "Müller, Hans: Herodot und seine Quellen. 3., überarb. Aufl. Berlin : Beispielverlag, 2019",
                "3., überarb. Aufl",
            ),
        ] {
            let r = parse("din1505", text).unwrap().unwrap();
            assert_eq!(r.get("title"), Some("Herodot und seine Quellen"), "{text}");
            assert_eq!(r.get("edition"), Some(edition), "{text}");
            assert_eq!(r.get("address"), Some("Berlin"), "{text}");
        }
        // a full stop inside the imprint ends no sentence: a
        // publisher's initials, and a place as German lists
        // abbreviate it (lang's probes of 2026-12-04: `S. Fischer`
        // lost both fields, `Frankfurt a. M.` gave the title a
        // piece of the place)
        for (text, title, place, publisher) in [
            (
                "Mann, Thomas: Der Zauberberg. Berlin : S. Fischer, 1924",
                "Der Zauberberg",
                "Berlin",
                "S. Fischer",
            ),
            (
                "Goethe, Johann Wolfgang von: Faust. Tübingen : J. G. Cotta, 1808",
                "Faust",
                "Tübingen",
                "J. G. Cotta",
            ),
            (
                "Goethe, Johann Wolfgang von: Faust. Tübingen : J.G. Cotta, 1808",
                "Faust",
                "Tübingen",
                "J.G. Cotta",
            ),
            (
                "Mann, Thomas ; Mann, Heinrich: Briefwechsel. Frankfurt am Main : S. Fischer, 1968",
                "Briefwechsel",
                "Frankfurt am Main",
                "S. Fischer",
            ),
            (
                "Mann, Thomas: Buddenbrooks. Frankfurt a. M. : Fischer, 1960",
                "Buddenbrooks",
                "Frankfurt a. M.",
                "Fischer",
            ),
            (
                "Mann, Thomas: Buddenbrooks. 2. Aufl. Frankfurt a. M. : S. Fischer, 1960",
                "Buddenbrooks",
                "Frankfurt a. M.",
                "S. Fischer",
            ),
            (
                "Alighieri, Dante: Die göttliche Komödie. Freiburg i. Br. : Herder, 1921",
                "Die göttliche Komödie",
                "Freiburg i. Br.",
                "Herder",
            ),
            (
                "Goethe, Johann Wolfgang von: Faust. Halle a. d. S. : M. Niemeyer, 1887",
                "Faust",
                "Halle a. d. S.",
                "M. Niemeyer",
            ),
            (
                "Goethe, Johann Wolfgang von: Faust. Neustadt a. d. Aisch : Schmidt, 1887",
                "Faust",
                "Neustadt a. d. Aisch",
                "Schmidt",
            ),
            (
                "Goethe, Johann Wolfgang von: Faust. Stuttgart [u. a.] : Reclam, 1986",
                "Faust",
                "Stuttgart [u. a.]",
                "Reclam",
            ),
            (
                "Tolstoi, Lew: Anna Karenina. St. Petersburg : A. F. Marx, 1903",
                "Anna Karenina",
                "St. Petersburg",
                "A. F. Marx",
            ),
            // a title's own last letter is no initial of the place
            (
                "Goethe, Johann Wolfgang von: Faust. Der Tragödie Teil I. Tübingen : Cotta, 1808",
                "Faust. Der Tragödie Teil I",
                "Tübingen",
                "Cotta",
            ),
        ] {
            let r = parse("din1505", text).unwrap().unwrap();
            assert_eq!(r.get("title"), Some(title), "{text}");
            assert_eq!(r.get("address"), Some(place), "{text}");
            assert_eq!(r.get("publisher"), Some(publisher), "{text}");
            assert_eq!(r.genus, Some("book"), "{text}");
        }
        // the host of a contribution has the same imprint
        let r = parse(
            "din1505",
            "Mann, Thomas: Tonio Kröger. In: Mann, Thomas: Frühe Erzählungen. Frankfurt a. M. : S. Fischer, 1981, S. 271–341",
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.get("booktitle"), Some("Frühe Erzählungen"));
        assert_eq!(r.get("address"), Some("Frankfurt a. M."));
        assert_eq!(r.get("publisher"), Some("S. Fischer"));
        assert_eq!(r.get("pages"), Some("271–341"));
        // a subtitle's colon is no imprint's: no place is made of
        // the title, with a sentence after the colon as before
        for text in [
            "Goethe, Johann Wolfgang von: Faust : eine Tragödie. Tübingen, 1808",
            "Goethe, Johann Wolfgang von: Faust : der Tragödie Teil I. Tübingen, 1808",
        ] {
            let r = parse("din1505", text).unwrap().unwrap();
            assert_eq!(r.get("address"), None, "{text}");
            assert_eq!(r.get("publisher"), None, "{text}");
            assert_eq!(r.get("year"), Some("1808"), "{text}");
        }
        // the address online follows the word URL, and no date of
        // access is read
        let r = parse(
            "din1505",
            "Müller, Hans: Herodot und seine Quellen. Berlin : Beispielverlag, 2019. – URL https://example.org/herodot. – Aktualisierungsdatum: 12.05.2020",
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.get("url"), Some("https://example.org/herodot"));
        assert_eq!(r.get("urldate"), None);
        assert_eq!(r.get("year"), Some("2019"));
        assert_eq!(r.get("publisher"), Some("Beispielverlag"));
        // no colon after a responsible party, no year, or prose
        // before the colon: null
        for text in [
            "VOLTAIRE. Candide, ou l'Optimisme. Genève : Cramer, 1759.",
            "Goethe, Johann Wolfgang von: Faust. Tübingen : Cotta",
            "Wie man sieht: das Jahr 1808 brachte den ersten Teil.",
        ] {
            assert!(parse("din1505", text).unwrap().is_none(), "{text}");
        }
    }

    /// ISO 690 (Readings draft 19): the full stop after the
    /// responsible party and a year make an entry, in the words of
    /// the English, the German and the French edition.
    #[test]
    fn iso690_book_online_article_and_contribution() {
        // the Readings' own example
        let r = parse(
            "iso690",
            "VOLTAIRE. Candide, ou l'Optimisme. Genève : Cramer, 1759.",
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.genus, Some("book"));
        assert_eq!(r.get("author"), Some("VOLTAIRE"));
        assert_eq!(r.get("title"), Some("Candide, ou l'Optimisme"));
        assert_eq!(r.get("address"), Some("Genève"));
        assert_eq!(r.get("publisher"), Some("Cramer"));
        assert_eq!(r.get("year"), Some("1759"));
        // a number, the colon without a space, the series, the ISBN
        let r = parse(
            "iso690",
            "3. MÜLLER, Hans. Herodotus and his sources. Berlin: Beispielverlag, 2019. Studies in ancient history. ISBN 978-3-16-148410-0.",
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.label.as_deref(), Some("3"));
        assert_eq!(r.get("author"), Some("MÜLLER, Hans"));
        assert_eq!(r.get("title"), Some("Herodotus and his sources"));
        assert_eq!(r.get("address"), Some("Berlin"));
        assert_eq!(r.get("publisher"), Some("Beispielverlag"));
        assert_eq!(r.get("year"), Some("2019"));
        assert_eq!(r.get("series"), Some("Studies in ancient history"));
        assert_eq!(r.get("isbn"), Some("978-3-16-148410-0"));
        // online, in each edition's words: the medium after the
        // title, the date seen (never the year), the address
        for (text, medium, seen, url) in [
            (
                "MÜLLER, Hans. Herodotus and his sources [online]. Berlin: Beispielverlag, 2019 [viewed 12 May 2020]. Available from: https://example.org/herodotus",
                "online",
                "12 May 2020",
                "https://example.org/herodotus",
            ),
            (
                "MÜLLER, Hans. Herodot und seine Quellen [online]. Berlin: Beispielverlag, 2019 [Zugriff am: 12.05.2020]. Verfügbar unter: https://example.org/herodot",
                "online",
                "12.05.2020",
                "https://example.org/herodot",
            ),
            (
                "MÜLLER, Hans. Hérodote et ses sources [en ligne]. Paris : Éditions Exemple, 2019 [consulté le 12 mai 2020]. Disponible à l'adresse : https://example.org/herodote",
                "en ligne",
                "12 mai 2020",
                "https://example.org/herodote",
            ),
            // the apostrophe as French pages print it (lang's probe
            // of 2026-12-04: no address, and the words a series)
            (
                "MÜLLER, Hans. Hérodote et ses sources [en ligne]. Paris : Éditions Exemple, 2019 [consulté le 12 mai 2020]. Disponible à l\u{2019}adresse : https://example.org/herodote",
                "en ligne",
                "12 mai 2020",
                "https://example.org/herodote",
            ),
        ] {
            let r = parse("iso690", text).unwrap().unwrap();
            assert_eq!(r.get("medium"), Some(medium), "{text}");
            assert_eq!(r.get("urldate"), Some(seen), "{text}");
            assert_eq!(r.get("url"), Some(url), "{text}");
            assert_eq!(r.get("series"), None, "{text}");
            assert_eq!(r.get("year"), Some("2019"), "{text}");
            assert_eq!(r.get("author"), Some("MÜLLER, Hans"), "{text}");
        }
        // an article after In, its numbering in each edition's words
        for (text, journal) in [
            (
                "MÜLLER, Hans. Herodotus and his sources. In: Journal of Ancient History. 2019, vol. 79, no. 3, pp. 45-52.",
                "Journal of Ancient History",
            ),
            (
                "MÜLLER, Hans. Herodot und seine Quellen. In: Zeitschrift für alte Geschichte. 2019, Bd. 79, Nr. 3, S. 45-52.",
                "Zeitschrift für alte Geschichte",
            ),
            (
                "MÜLLER, Hans. Hérodote et ses sources. Dans : Revue d'histoire ancienne. 2019, vol. 79, n° 3, p. 45-52.",
                "Revue d'histoire ancienne",
            ),
        ] {
            let r = parse("iso690", text).unwrap().unwrap();
            assert_eq!(r.genus, Some("article"), "{text}");
            assert_eq!(r.get("journal"), Some(journal), "{text}");
            assert_eq!(r.get("year"), Some("2019"), "{text}");
            assert_eq!(r.get("volume"), Some("79"), "{text}");
            assert_eq!(r.get("number"), Some("3"), "{text}");
            assert_eq!(r.get("pages"), Some("45–52"), "{text}");
        }
        // an article stands without In too: the serial is known by
        // the numbering after it, also where that is pages alone
        for text in [
            "MÜLLER, Hans. Herodotus and his sources. Journal of Ancient History. 2019, vol. 79, no. 3, pp. 45-52.",
            "MÜLLER, Hans. Herodotus and his sources. Journal of Ancient History. 2019, pp. 45-52.",
        ] {
            let r = parse("iso690", text).unwrap().unwrap();
            assert_eq!(r.genus, Some("article"), "{text}");
            assert_eq!(r.get("title"), Some("Herodotus and his sources"), "{text}");
            assert_eq!(
                r.get("journal"),
                Some("Journal of Ancient History"),
                "{text}"
            );
            assert_eq!(r.get("year"), Some("2019"), "{text}");
            assert_eq!(r.get("pages"), Some("45–52"), "{text}");
        }
        // the edition is the element that ends in ed., Aufl., éd.
        for (text, edition) in [
            (
                "MÜLLER, Hans. Herodotus and his sources. 2nd ed. Berlin: Beispielverlag, 2019.",
                "2nd ed",
            ),
            (
                "MÜLLER, Hans. Herodot und seine Quellen. 3., überarb. Aufl. Berlin: Beispielverlag, 2019.",
                "3., überarb. Aufl",
            ),
            (
                "MÜLLER, Hans. Hérodote et ses sources. 2e éd. Paris : Éditions Exemple, 2019.",
                "2e éd",
            ),
        ] {
            let r = parse("iso690", text).unwrap().unwrap();
            assert_eq!(r.genus, Some("book"), "{text}");
            assert_eq!(r.get("edition"), Some(edition), "{text}");
            assert_eq!(r.get("year"), Some("2019"), "{text}");
            assert!(r.get("publisher").is_some(), "{text}");
        }
        // the edition's word for a thesis marks it
        let r = parse(
            "iso690",
            "SCHMIDT, Anna. Les sources d'Hérodote. Thèse. Paris : Université Exemple, 2019.",
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.genus, Some("thesis"));
        assert_eq!(r.get("year"), Some("2019"));
        // a contribution: the host's own party, then its title
        let r = parse(
            "iso690",
            "SCHMIDT, Anna. The Persian wars. In: MÜLLER, Hans (ed.). Herodotus and his sources. Berlin: Beispielverlag, 2019, pp. 101-159.",
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.genus, Some("incollection"));
        assert_eq!(r.get("author"), Some("SCHMIDT, Anna"));
        assert_eq!(r.get("title"), Some("The Persian wars"));
        assert_eq!(r.get("booktitle"), Some("Herodotus and his sources"));
        assert_eq!(r.get("address"), Some("Berlin"));
        assert_eq!(r.get("publisher"), Some("Beispielverlag"));
        assert_eq!(r.get("year"), Some("2019"));
        assert_eq!(r.get("pages"), Some("101–159"));
        // no full stop after a responsible party, prose, or a year
        // that is only the date seen: null
        for text in [
            "Goethe, Johann Wolfgang von: Faust. Tübingen : Cotta, 1808",
            "It was the year 1759. Candide appeared in Geneva.",
            "MÜLLER, Hans. Herodotus and his sources [online] [viewed 12 May 2020]. Available from: https://example.org/herodotus",
        ] {
            assert!(parse("iso690", text).unwrap().is_none(), "{text}");
        }
    }

    #[test]
    fn unknown_standard_and_citations() {
        let e = parse("apa", "x").unwrap_err();
        assert!(
            e.contains("gost, gb7714, din1505, iso690, cmos, ams"),
            "{e}"
        );
        let c = citations(
            "As shown [12] and [3, 7] and [12–14, с. 45]; see (Иванов, 2019) and (Smith et al. 2019, 45) and (王, 2015).",
        );
        let nums: Vec<String> = c
            .iter()
            .filter_map(|c| match &c.key {
                CitationKey::Number(n) => Some(n.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(nums, ["12", "3", "7", "12", "13", "14"]);
        assert_eq!(c[5].locator.as_deref(), Some("с. 45"));
        let ay: Vec<(String, String, Option<String>)> = c
            .iter()
            .filter_map(|c| match &c.key {
                CitationKey::AuthorYear { party, year } => {
                    Some((party.clone(), year.clone(), c.locator.clone()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(ay.len(), 3, "{c:?}");
        assert_eq!(ay[0], ("Иванов".to_string(), "2019".to_string(), None));
        assert_eq!(
            ay[1],
            (
                "Smith et al.".to_string(),
                "2019".to_string(),
                Some("45".to_string())
            )
        );
        assert_eq!(ay[2], ("王".to_string(), "2015".to_string(), None));
        let entries = vec![
            (
                "1".to_string(),
                Some("Иванов, И. И.".to_string()),
                Some("2019".to_string()),
            ),
            (
                "2".to_string(),
                Some("Smith, John".to_string()),
                Some("2019".to_string()),
            ),
        ];
        assert_eq!(resolve_author_year("Иванов", "2019", &entries), Some("1"));
        assert_eq!(
            resolve_author_year("Smith et al.", "2019", &entries),
            Some("2")
        );
        assert_eq!(resolve_author_year("Smith", "2018", &entries), None);
    }

    /// Pages given as several spans are kept whole under every
    /// standard, in the order written, each span with its dash and a
    /// comma between them; a further span is one that goes on upward
    /// from the last (lang's finding R2 of 2026-12-08: every reader
    /// kept one span, Chicago's and GOST's lost the field).
    #[test]
    fn several_spans_of_pages_are_kept_whole() {
        assert_eq!(
            leading_spans("46-49, 64-66.").as_deref(),
            Some("46–49, 64–66")
        );
        assert_eq!(
            leading_spans(" 891-921,1000-1002").as_deref(),
            Some("891–921, 1000–1002")
        );
        assert_eq!(
            page_spans(" 161–176, 180–182.").as_deref(),
            Some("161–176, 180–182")
        );
        assert_eq!(page_spans("45–52").as_deref(), Some("45–52"));
        assert_eq!(page_spans("45–52, с ил."), None);
        // a number that does not go on upward is no further page,
        // and neither is one that a word follows
        assert_eq!(
            pages_after("S. 12, 3. Aufl.", &["S."]).as_deref(),
            Some("12")
        );
        assert_eq!(
            pages_after("p. 46-49, 64a.", &["p."]).as_deref(),
            Some("46–49")
        );
        let pages = |standard: &str, text: &str| {
            parse(standard, text)
                .unwrap()
                .expect("a reference")
                .get("pages")
                .map(str::to_string)
        };
        assert_eq!(
            pages(
                "iso690",
                "JUNG, Carl Gustav. The Concept of the Collective Unconscious. St Bartholomew's Hospital Journal. 1936-1937, vol. 44, p. 46-49, 64-66."
            )
            .as_deref(),
            Some("46–49, 64–66")
        );
        assert_eq!(
            pages(
                "din1505",
                "Einstein, Albert: Zur Elektrodynamik bewegter Körper. In: Annalen der Physik 17 (1905), Nr. 10, S. 891-921"
            )
            .as_deref(),
            Some("891–921")
        );
        assert_eq!(
            pages(
                "gost",
                "Иванов, И. И. Геродот и его источники / И. И. Иванов // Вестник древней истории. – 2019. – Т. 79, № 3. – С. 45–52, 60–61."
            )
            .as_deref(),
            Some("45–52, 60–61")
        );
        assert_eq!(
            pages(
                "gb7714",
                "王明, 李华. 《论语》成书考[J]. 文史哲, 2015, 10(3): 12-15, 20-22."
            )
            .as_deref(),
            Some("12–15, 20–22")
        );
        let book = fields(
            "gb7714",
            "[1] 司马迁. 史记[M]. 北京: 中华书局, 1959: 100-120, 130-135.",
        );
        assert_eq!(get(&book, "pages"), Some("100–120, 130–135"));
        assert_eq!(get(&book, "year"), Some("1959"));
        assert_eq!(get(&book, "publisher"), Some("中华书局"));
        // (a year that closes a book's entry is no page)
        let plain = fields("gb7714", "[1] 司马迁. 史记[M]. 北京: 中华书局, 1959.");
        assert_eq!(get(&plain, "year"), Some("1959"));
        assert_eq!(get(&plain, "pages"), None);
        assert_eq!(
            pages(
                "ams",
                "G. Cantor, Über eine Eigenschaft des Inbegriffes aller reellen algebraischen Zahlen, J. Reine Angew. Math. 77 (1874), 258–262, 264."
            )
            .as_deref(),
            Some("258–262, 264")
        );
        assert_eq!(
            pages(
                "cmos",
                "Conrad, Joseph. \"The Heart of Darkness.\" Blackwood's Edinburgh Magazine 165, no. 1000 (1899): 193–220, 479–502."
            )
            .as_deref(),
            Some("193–220, 479–502")
        );
        assert_eq!(
            pages(
                "cmos",
                "Johnson, Samuel. \"The Life of Milton.\" In The Lives of the Most Eminent English Poets, 101–159, 170–180. London: Bathurst, 1781."
            )
            .as_deref(),
            Some("101–159, 170–180")
        );
        // (the last span is the chapter's anchor: a number before
        // it that does not stand below it is none of its pages)
        assert_eq!(
            pages(
                "cmos",
                "Johnson, Samuel. \"The Life of Milton.\" In The Lives of the Most Eminent English Poets, 1781, 101–159. London: Bathurst, 1781."
            )
            .as_deref(),
            Some("101–159")
        );
    }

    /// A serial's title under ISO 690 is everything between the
    /// article's title and the numbering, the full stops inside it
    /// included (R1); under DIN 1505-2 a span of years in the
    /// journal's parenthesis gives its first (R3); and a volume's
    /// designation that is an element of its own is the entry's
    /// volume, a digit before a full stop being no initial (R4).
    #[test]
    fn a_serials_title_a_span_of_years_and_a_volume_alone() {
        let r = parse(
            "iso690",
            "JUNG, Carl Gustav. The Concept of the Collective Unconscious. St. Bartholomew's Hospital Journal. 1936, vol. 44, p. 46-49, 64-66.",
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.genus, Some("article"));
        assert_eq!(r.get("journal"), Some("St. Bartholomew's Hospital Journal"));
        assert_eq!(r.get("volume"), Some("44"));
        assert_eq!(r.get("year"), Some("1936"));
        let r = parse(
            "iso690",
            "CANTOR, Georg. Über eine Eigenschaft des Inbegriffes aller reellen algebraischen Zahlen. J. Reine Angew. Math. 1874, vol. 77, p. 258-262.",
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.get("journal"), Some("J. Reine Angew. Math"));
        assert_eq!(r.get("pages"), Some("258–262"));
        // a host after In is the serial where the numbering follows
        let r = parse(
            "iso690",
            "EINSTEIN, Albert. Zur Elektrodynamik bewegter Körper. In: Annalen der Physik. 1905, vol. 17, no. 10, p. 891-921.",
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.genus, Some("article"));
        assert_eq!(r.get("journal"), Some("Annalen der Physik"));
        assert_eq!(r.get("number"), Some("10"));
        for parenthesis in ["1936/37", "1936/1937", "1936-37", "1936–1937", "1936"] {
            let r = parse(
                "din1505",
                &format!(
                    "Jung, Carl Gustav: The Concept of the Collective Unconscious. In: St. Bartholomew's Hospital Journal 44 ({parenthesis}), S. 46-49, 64-66"
                ),
            )
            .unwrap()
            .unwrap();
            assert_eq!(r.genus, Some("article"), "{parenthesis}");
            assert_eq!(
                r.get("journal"),
                Some("St. Bartholomew's Hospital Journal"),
                "{parenthesis}"
            );
            assert_eq!(r.get("volume"), Some("44"), "{parenthesis}");
            assert_eq!(r.get("year"), Some("1936"), "{parenthesis}");
            assert_eq!(r.get("pages"), Some("46–49, 64–66"), "{parenthesis}");
        }
        // (a parenthesis that is no year and no span of years is no
        // journal's numbering, as before)
        let r = parse(
            "din1505",
            "Jung, Carl Gustav: The Concept of the Collective Unconscious. In: St. Bartholomew's Hospital Journal 44 (1936/7), S. 46-49",
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.genus, Some("incollection"));
        for entry in [
            "Alighieri, Dante. La divina commedia. Vol. 1. Rome: Fulgoni, 1791.",
            "ALIGHIERI, Dante. La divina commedia. Rome : Fulgoni, 1791. Vol. 1.",
            "ALIGHIERI, Dante. La divina commedia. Bd. 1. Rom : Fulgoni, 1791.",
        ] {
            let r = parse("iso690", entry).unwrap().unwrap();
            assert_eq!(r.genus, Some("book"), "{entry}");
            assert_eq!(r.get("volume"), Some("1"), "{entry}");
            assert_eq!(r.get("publisher"), Some("Fulgoni"), "{entry}");
            assert_eq!(r.get("year"), Some("1791"), "{entry}");
            assert_eq!(r.get("series"), None, "{entry}");
            assert!(
                matches!(r.get("address"), Some("Rome" | "Rom")),
                "{entry}: {:?}",
                r.get("address")
            );
        }
        // an edition numbered by one digit is still the edition
        let r = parse(
            "iso690",
            "GOETHE, Johann Wolfgang von. Faust. 3. Aufl. Tübingen : Cotta, 1808.",
        )
        .unwrap()
        .unwrap();
        assert_eq!(r.get("edition"), Some("3. Aufl"));
        assert_eq!(r.get("address"), Some("Tübingen"));
        assert_eq!(r.get("volume"), None);
    }
}
