//! The numeric reading of text (spec: The Numeric Fragment, and
//! chapter 7's "Delimited Text"): the canonical form — digits, an
//! optional sign, `.` as the decimal point, an optional exponent,
//! and the underscore between two digits as the one group
//! separator, as in the language's own literals — and, under a
//! declared convention, grouped digits. A source that declares no
//! convention is read in the canonical form (the user's ruling of
//! 2026-12-03): `1_234` reads 1234 and `1,234` has no reading.
//! Under `point` `,` groups thousands; under `comma` `,` is the
//! decimal point and `.` groups; under either a space, U+00A0,
//! U+202F and the apostrophe group. A group is exactly three
//! digits, so `12,50` under `point` has no reading (an aggregate
//! omits it rather than counting it wrong) and `1,234` reads 1234.
//! Until 0.76.0 `point` was the convention of a source that
//! declared none.

use crate::value::Value;

/// The convention a text's numbers are read under: the canonical
/// form where the source declares none, or the source's declaration
/// (`?decimal=`, a locale named in the query), which says which
/// character is the decimal point and admits the convention's group
/// separators.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Decimal {
    /// None declared: the point, and the underscore between two
    /// digits as the one group separator.
    #[default]
    Canonical,
    Point,
    Comma,
}

impl Decimal {
    pub fn from_label(label: &str) -> Option<Decimal> {
        match label.trim().to_ascii_lowercase().as_str() {
            "point" | "." => Some(Decimal::Point),
            "comma" | "," => Some(Decimal::Comma),
            _ => None,
        }
    }
}

/// Read `text` as a number under the convention: an exact `Int`
/// when the text has integer form, a finite `Float` otherwise,
/// `None` when it has no reading.
pub fn read(text: &str, decimal: Decimal) -> Option<Value> {
    // Plain decimal digits, with a point between them or with none,
    // are the common numeric text (a cell of a CSV, a JSON number's
    // text) and are read where they stand: the canonical form below
    // is the text itself for them, and making it cost three or four
    // allocations a number.
    if let Some(value) = plain(text, decimal) {
        return Some(value);
    }
    read_any(text, decimal)
}

/// The number a text of plain decimal digits spells, and nothing
/// around it: a whole number, `-?[0-9]{1,18}` (eighteen digits are
/// under the integer bound whatever they are, so no step can
/// overflow), or digits on both sides of a point, `-?[0-9]+\.[0-9]+`,
/// where the point is the convention's decimal mark (under the
/// comma's convention it parts groups). Anything else (a sign `+`,
/// a space, a group separator, an exponent, a nineteenth digit of a
/// whole number) is `None` and is read the long way.
#[inline]
fn plain(text: &str, decimal: Decimal) -> Option<Value> {
    let bytes = text.as_bytes();
    let (negative, digits) = match bytes.split_first() {
        Some((b'-', rest)) => (true, rest),
        _ => (false, bytes),
    };
    let mut n: i64 = 0;
    let mut whole = 0;
    while whole < digits.len() {
        let d = digits[whole].wrapping_sub(b'0');
        if d > 9 {
            break;
        }
        if whole < 18 {
            n = n * 10 + i64::from(d);
        }
        whole += 1;
    }
    if whole == 0 {
        return None;
    }
    if whole == digits.len() {
        return (whole <= 18).then(|| Value::Int(if negative { -n } else { n }));
    }
    let fraction = &digits[whole + 1..];
    if digits[whole] != b'.'
        || decimal == Decimal::Comma
        || fraction.is_empty()
        || !fraction.iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    text.parse::<f64>()
        .ok()
        .filter(|f| f.is_finite())
        .map(Value::Float)
}

/// [`read`] for every form: the reading that `plain` shortens.
fn read_any(text: &str, decimal: Decimal) -> Option<Value> {
    // The three floats Python spells by name read back by it.
    match text.trim() {
        "nan" => return Some(Value::Float(f64::NAN)),
        "inf" => return Some(Value::Float(f64::INFINITY)),
        "-inf" => return Some(Value::Float(f64::NEG_INFINITY)),
        _ => {}
    }
    let canonical = canonical(text.trim(), decimal)?;
    if let Ok(n) = canonical.parse::<i64>() {
        return Some(Value::Int(n));
    }
    // Text of integer form past the integer bound has no numeric
    // reading and stays text (ruling 2026-11-10): as a float it lost
    // its last digits, and two identifiers of twenty digits that
    // differ in the last one compared equal. A literal in a query is
    // the parser's, and stays the float.
    if canonical
        .bytes()
        .enumerate()
        .all(|(i, b)| b.is_ascii_digit() || (i == 0 && (b == b'-' || b == b'+')))
    {
        return None;
    }
    canonical
        .parse::<f64>()
        .ok()
        .filter(|f| f.is_finite())
        .map(Value::Float)
}

/// Rewrite `text` into the canonical form the parsers take, or
/// `None` when it is not a number under the convention. The
/// grammar: `[+-] digits-with-groups [dec fraction] [e [+-] digits]`
/// — groups only in the integer part, each exactly three digits
/// after the first group of one to three.
pub fn canonical(text: &str, decimal: Decimal) -> Option<String> {
    // The canonical form's one group separator stands between two
    // digits, of the integer part or of the fraction, as in a
    // literal (`1_000.000_1`); nowhere else, and never in the
    // exponent.
    let ungrouped;
    let text = if decimal == Decimal::Canonical && text.contains('_') {
        let chars: Vec<char> = text.chars().collect();
        let mut out = String::with_capacity(text.len());
        let mut exponent = false;
        for (k, &c) in chars.iter().enumerate() {
            if c == '_' {
                let between = !exponent
                    && k > 0
                    && chars[k - 1].is_ascii_digit()
                    && chars.get(k + 1).is_some_and(|n| n.is_ascii_digit());
                if !between {
                    return None;
                }
                continue;
            }
            exponent |= c == 'e' || c == 'E';
            out.push(c);
        }
        ungrouped = out;
        ungrouped.as_str()
    } else {
        text
    };
    // (the decimal mark, and the convention's own group mark beside
    // the spaces and the apostrophes a declared convention admits)
    let (dec, group) = match decimal {
        Decimal::Canonical => ('.', None),
        Decimal::Point => ('.', Some(',')),
        Decimal::Comma => (',', Some('.')),
    };
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    if let Some(&c) = chars.peek()
        && (c == '+' || c == '-')
    {
        out.push(c);
        chars.next();
    }
    // The integer part, with its groups.
    let mut int_digits = String::new();
    let mut groups: Vec<usize> = vec![0];
    let mut grouped = false;
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() {
            int_digits.push(c);
            *groups.last_mut().unwrap() += 1;
            chars.next();
        } else if group.is_some()
            && (Some(c) == group
                || c == ' '
                || c == '\u{A0}'
                || c == '\u{202F}'
                || c == '\''
                || c == '\u{2019}')
        {
            if *groups.last().unwrap() == 0 {
                return None;
            }
            grouped = true;
            groups.push(0);
            chars.next();
        } else {
            break;
        }
    }
    if int_digits.is_empty() && !matches!(chars.peek(), Some(c) if *c == dec) {
        return None;
    }
    if grouped {
        // The first group one to three digits, every later group
        // exactly three; a separator with nothing after it is not
        // a group.
        let (first, rest) = groups.split_first()?;
        if *first == 0 || *first > 3 || rest.iter().any(|g| *g != 3) {
            return None;
        }
    }
    out.push_str(&int_digits);
    // The fraction.
    if let Some(&c) = chars.peek()
        && c == dec
    {
        chars.next();
        let mut frac = String::new();
        while let Some(&c) = chars.peek() {
            if c.is_ascii_digit() {
                frac.push(c);
                chars.next();
            } else {
                break;
            }
        }
        if frac.is_empty() && int_digits.is_empty() {
            return None;
        }
        if int_digits.is_empty() {
            out.push('0');
        }
        out.push('.');
        out.push_str(&frac);
    }
    // The exponent.
    if let Some(&c) = chars.peek()
        && (c == 'e' || c == 'E')
    {
        chars.next();
        out.push('e');
        if let Some(&s) = chars.peek()
            && (s == '+' || s == '-')
        {
            out.push(s);
            chars.next();
        }
        let mut exp = String::new();
        while let Some(&c) = chars.peek() {
            if c.is_ascii_digit() {
                exp.push(c);
                chars.next();
            } else {
                break;
            }
        }
        if exp.is_empty() {
            return None;
        }
        out.push_str(&exp);
    }
    if chars.next().is_some() {
        return None;
    }
    Some(out)
}

/// The languages whose decimal convention is carried, by convention:
/// the point, then the comma. What `number(LOCALE)` names when it
/// refuses a locale it does not carry.
pub const POINT_LANGUAGES: &[&str] = &[
    "en", "ja", "zh", "ko", "th", "hi", "he", "ms", "fil", "sw", "ga", "cy", "mt", "ur", "ta",
    "te", "kn", "ml", "bn", "gu", "mr", "pa", "my", "km", "lo", "si", "ne", "ar", "fa",
];
pub const COMMA_LANGUAGES: &[&str] = &[
    "ru", "uk", "be", "bg", "sr", "hr", "bs", "sl", "mk", "cs", "sk", "pl", "hu", "ro", "de", "fr",
    "it", "es", "pt", "nl", "da", "sv", "nb", "nn", "no", "fi", "is", "et", "lv", "lt", "el", "tr",
    "az", "kk", "ky", "uz", "tg", "mn", "ka", "hy", "sq", "ca", "eu", "gl", "af", "id", "vi", "lb",
    "fo", "fy", "rm", "br", "oc", "sc", "co",
];

/// `number(LOCALE)`: the convention a locale writes numbers in,
/// from a small table of CLDR's decimal and group symbols — the
/// locale's language decides, with the regions that differ from
/// their language's rule listed by themselves. Unknown locales
/// have no table and the reading is `None`.
pub fn locale_convention(locale: &str) -> Option<Decimal> {
    let locale = locale.trim().replace('_', "-");
    let lower = locale.to_ascii_lowercase();
    // A region the CLDR tailors writes its own symbols.
    if let Some(r) = crate::regional::regional(&locale) {
        return Some(if r.decimal == '.' {
            Decimal::Point
        } else {
            Decimal::Comma
        });
    }
    let lang = lower.split('-').next().unwrap_or("");
    if POINT_LANGUAGES.contains(&lang) {
        return Some(Decimal::Point);
    }
    if COMMA_LANGUAGES.contains(&lang) {
        return Some(Decimal::Comma);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The short reading of plain digits answers what the long one
    /// does, for every text: each text of up to four characters over
    /// the characters a number is written with, and whole numbers of
    /// every length to twenty digits with the bounds among them,
    /// under the three conventions.
    #[test]
    fn plain_digits_read_as_the_long_reading_reads_them() {
        let same = |text: &str| {
            for d in [Decimal::Canonical, Decimal::Point, Decimal::Comma] {
                assert_eq!(
                    format!("{:?}", read(text, d)),
                    format!("{:?}", read_any(text, d)),
                    "{text:?} under {d:?}"
                );
            }
        };
        let alphabet = ["0", "1", "7", "9", "-", "+", " ", "_", ".", ",", "e", "'"];
        let mut texts = vec![String::new()];
        for _ in 0..4 {
            let longer: Vec<String> = texts
                .iter()
                .flat_map(|t| alphabet.iter().map(move |c| format!("{t}{c}")))
                .collect();
            for t in &longer {
                same(t);
            }
            texts = longer;
        }
        same("");
        for len in 1..=20 {
            for digit in ["0", "1", "9"] {
                let n = digit.repeat(len);
                same(&n);
                same(&format!("-{n}"));
                same(&format!("+{n}"));
                same(&format!("0{n}"));
                same(&format!("{n} "));
            }
        }
        for n in [
            "9223372036854775807",
            "9223372036854775808",
            "-9223372036854775808",
            "-9223372036854775809",
            "999999999999999999",
            "-999999999999999999",
            "1000000000000000000",
            "-0",
            "00",
            "-",
            "٣",
            "１２",
        ] {
            same(n);
        }
        for len in [1, 2, 17, 18, 19, 25] {
            for digit in ["0", "1", "9"] {
                let n = digit.repeat(len);
                for fraction in ["0", "5", "425", "000001", "99999999999999999999"] {
                    same(&format!("{n}.{fraction}"));
                    same(&format!("-{n}.{fraction}"));
                    same(&format!("+{n}.{fraction}"));
                    same(&format!("{n}.{fraction}e3"));
                    same(&format!("{n}.{fraction} "));
                    same(&format!("{n},{fraction}"));
                }
                same(&format!("{n}."));
                same(&format!(".{n}"));
                same(&format!("{n}.{n}.{n}"));
            }
        }
        // and the short reading is taken where it should be
        let p = |text: &str| plain(text, Decimal::Canonical);
        assert_eq!(p("42"), Some(Value::Int(42)));
        assert_eq!(p("-7"), Some(Value::Int(-7)));
        assert_eq!(p("007"), Some(Value::Int(7)));
        assert_eq!(
            p("999999999999999999"),
            Some(Value::Int(999_999_999_999_999_999))
        );
        assert_eq!(p("14.4542"), Some(Value::Float(14.4542)));
        assert_eq!(p("-0.5"), Some(Value::Float(-0.5)));
        assert_eq!(
            plain("14.4542", Decimal::Point),
            Some(Value::Float(14.4542))
        );
        for long_way in [
            "1000000000000000000",
            "+3",
            " 3",
            "1_000",
            "3.",
            ".5",
            "1.5e3",
            "1.2.3",
            "-",
            "",
        ] {
            assert_eq!(p(long_way), None, "{long_way:?}");
        }
        // under the comma's convention the point parts groups
        assert_eq!(plain("1.234", Decimal::Comma), None);
        assert_eq!(read("1.234", Decimal::Comma), Some(Value::Int(1234)));
    }

    #[test]
    fn canonical_and_grouped_under_point() {
        let r = |s: &str| read(s, Decimal::Point);
        assert_eq!(r("42"), Some(Value::Int(42)));
        assert_eq!(r("-7"), Some(Value::Int(-7)));
        assert_eq!(r("+3.5"), Some(Value::Float(3.5)));
        assert_eq!(r("1e3"), Some(Value::Float(1000.0)));
        assert_eq!(r("1,234"), Some(Value::Int(1234)));
        assert_eq!(r("1,234,567.89"), Some(Value::Float(1234567.89)));
        assert_eq!(r("1 234"), Some(Value::Int(1234)));
        assert_eq!(r("1\u{A0}234\u{202F}567"), Some(Value::Int(1234567)));
        assert_eq!(r("1'234.5"), Some(Value::Float(1234.5)));
        assert_eq!(r(".5"), Some(Value::Float(0.5)));
        // not numbers under point
        assert_eq!(r("12,50"), None);
        assert_eq!(r("1,2345"), None);
        assert_eq!(r("1234,567"), None);
        assert_eq!(r(",5"), None);
        assert_eq!(r("1,"), None);
        assert_eq!(r("abc"), None);
        assert_eq!(r("1_000"), None);
        assert_eq!(r(""), None);
        // the three floats Python spells by name, and only those
        assert!(matches!(r("inf"), Some(Value::Float(f)) if f == f64::INFINITY));
        assert!(matches!(r("-inf"), Some(Value::Float(f)) if f == f64::NEG_INFINITY));
        assert!(matches!(r("nan"), Some(Value::Float(f)) if f.is_nan()));
        assert_eq!(r("Infinity"), None);
        assert_eq!(r("NaN"), None);
    }

    /// None declared (the user's ruling of 2026-12-03): the point,
    /// and the underscore between two digits as in a literal. The
    /// comma, the space and the apostrophe group under a declared
    /// convention only.
    #[test]
    fn the_canonical_form_where_none_is_declared() {
        let r = |s: &str| read(s, Decimal::Canonical);
        assert_eq!(r("42"), Some(Value::Int(42)));
        assert_eq!(r("-7"), Some(Value::Int(-7)));
        assert_eq!(r("+3.5"), Some(Value::Float(3.5)));
        assert_eq!(r("1e3"), Some(Value::Float(1000.0)));
        assert_eq!(r(".5"), Some(Value::Float(0.5)));
        // the underscore, wherever a literal takes it
        assert_eq!(r("1_234"), Some(Value::Int(1234)));
        assert_eq!(r("-1_234_567.5"), Some(Value::Float(-1234567.5)));
        assert_eq!(r("12_34_5"), Some(Value::Int(12345)));
        assert_eq!(r("0.000_1"), Some(Value::Float(0.0001)));
        assert_eq!(r("1__0"), None);
        assert_eq!(r("_1"), None);
        assert_eq!(r("1_"), None);
        assert_eq!(r("1_.5"), None);
        assert_eq!(r("1e1_0"), None);
        // no other group separator
        assert_eq!(r("1,234"), None);
        assert_eq!(r("1,234,567.89"), None);
        assert_eq!(r("1 234"), None);
        assert_eq!(r("1\u{A0}234"), None);
        assert_eq!(r("1'234.5"), None);
        assert_eq!(r("12,50"), None);
        assert_eq!(Decimal::default(), Decimal::Canonical);
        // a declared convention does not admit the underscore
        assert_eq!(read("1_234", Decimal::Point), None);
        assert_eq!(read("1_234", Decimal::Comma), None);
    }

    #[test]
    fn comma_convention() {
        let r = |s: &str| read(s, Decimal::Comma);
        assert_eq!(r("12,50"), Some(Value::Float(12.5)));
        assert_eq!(r("1 234,5"), Some(Value::Float(1234.5)));
        assert_eq!(r("1.234.567"), Some(Value::Int(1234567)));
        assert_eq!(r("9.75"), None);
        assert_eq!(r("1.234,5"), Some(Value::Float(1234.5)));
        assert_eq!(r("42"), Some(Value::Int(42)));
    }

    #[test]
    fn locales() {
        assert_eq!(locale_convention("ru-RU"), Some(Decimal::Comma));
        assert_eq!(locale_convention("de-CH"), Some(Decimal::Point));
        assert_eq!(locale_convention("de"), Some(Decimal::Comma));
        assert_eq!(locale_convention("en-US"), Some(Decimal::Point));
        assert_eq!(locale_convention("xx-YY"), None);
    }
}
