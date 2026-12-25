//! TOML adapter for Quarb. TOML maps onto the JSON data model, so
//! a document parses to a [`quarb_json::JsonAdapter`] — the JSON
//! recipes apply to a `.toml` file unchanged.
//!
//! Two of TOML's values have no word in JSON, and are read as what
//! they are, as the CBOR adapter reads the same values (the user's
//! rulings AS238 and AS239 of 2026-12-10):
//!
//! - A float that is no finite number, `inf` and `nan` with a sign
//!   or without one, is that float (`inf`, `-inf`, `nan`). It was
//!   read as null.
//! - An offset date-time, a date and a time with `Z` or a numeric
//!   offset, is an instant, a point of the timeline:
//!   `[::when > 2026-01-01]` compares on it, and `::when + 1_d` is
//!   the same time a day later. It was read as its text.
//!
//! A local date-time, a local date and a local time say no offset,
//! so none of them is a point of the timeline: each is read as the
//! text it is written as.
//!
//! One answer is TOML's own: `:::type` names a container by TOML's
//! word for it, `table` or `array`, where a JSON file answers
//! `object` or `array`.

use quarb_json::{JsonAdapter, Kept, Reading};
use serde::de::{Deserialize, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Value as Json;

/// A TOML text that does not parse, in one line: the library's
/// message and its place, "duplicate key at line 3, column 1". The
/// library's own text is a block of six lines, the source line with
/// a caret under it between its place and its message, which no
/// line of a diagnostic can hold: an error at the mount printed over
/// six lines, its lead on a line of its own (lang's use of the
/// fourth working pin, 2026-12-23).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError(String);

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ParseError {}

impl ParseError {
    fn of(e: &toml::de::Error, text: &str) -> Self {
        let message = e
            .message()
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        // the place as the library counts it: the line of the span's
        // first byte, and the characters before it on that line
        let place = e
            .span()
            .and_then(|span| text.get(..span.start))
            .map(|before| {
                let line = before.matches('\n').count() + 1;
                let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
                format!(" at line {line}, column {column}")
            })
            .unwrap_or_default();
        ParseError(format!("{message}{place}"))
    }
}

/// Parse TOML `text` into a JSON-model adapter.
pub fn parse(text: &str) -> Result<JsonAdapter, ParseError> {
    parse_as(text, Reading::Node)
}

/// Parse TOML `text` under the given reading (the property reading
/// is `toml2:FILE`).
pub fn parse_as(text: &str, reading: Reading) -> Result<JsonAdapter, ParseError> {
    let mut kept = Kept::new();
    let value = read(text, &mut kept).map_err(|e| ParseError::of(&e, text))?;
    // TOML's own words for its containers, as `:::type` answers
    // them (the user's ruling of 2026-12-22, "the table as given"):
    // a table was JSON's `object`.
    Ok(JsonAdapter::from_json_value_as(value, reading)
        .restore(kept)
        .with_container_types("table", "array"))
}

/// The document in the JSON data model, what the model cannot write
/// kept beside it for the adapter ([`Kept`]).
fn read(text: &str, kept: &mut Kept) -> Result<Json, toml::de::Error> {
    Reader { kept }.deserialize(toml::Deserializer::parse(text)?)
}

/// The key of the one-key table the `toml` crate carries a date-time
/// through serde in, over the date-time's text.
const DATE_TIME: &str = "$__toml_private_datetime";

/// One value of a document, read into the JSON value as that
/// value's own reader reads it (a document was read by it, straight
/// from the crate's deserializer), but for two things. A float that
/// is no finite number is kept as the float, where that reader has
/// null for it. And a date-time is a scalar, an instant kept for
/// the adapter or a text: the crate hands one over as a table of
/// one key, its own ([`DATE_TIME`]), which was undone in a walk of
/// the value after the reading.
struct Reader<'k> {
    kept: &'k mut Kept,
}

impl<'de> DeserializeSeed<'de> for Reader<'_> {
    type Value = Json;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Json, D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Reader<'_> {
    type Value = Json;

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a TOML value")
    }
    fn visit_bool<E>(self, v: bool) -> Result<Json, E> {
        Ok(Json::Bool(v))
    }
    fn visit_i64<E>(self, v: i64) -> Result<Json, E> {
        Ok(Json::Number(v.into()))
    }
    fn visit_u64<E>(self, v: u64) -> Result<Json, E> {
        Ok(Json::Number(v.into()))
    }
    // (a whole number past 64 bits is the JSON number's to take or to
    // refuse, as it was)
    fn visit_i128<E: serde::de::Error>(self, v: i128) -> Result<Json, E> {
        serde_json::Number::deserialize(serde::de::value::I128Deserializer::new(v))
            .map(Json::Number)
    }
    fn visit_u128<E: serde::de::Error>(self, v: u128) -> Result<Json, E> {
        serde_json::Number::deserialize(serde::de::value::U128Deserializer::new(v))
            .map(Json::Number)
    }
    fn visit_f64<E>(self, v: f64) -> Result<Json, E> {
        Ok(self.kept.float(v))
    }
    fn visit_str<E>(self, v: &str) -> Result<Json, E> {
        Ok(self.kept.text(v.to_owned()))
    }
    fn visit_string<E>(self, v: String) -> Result<Json, E> {
        Ok(self.kept.text(v))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Json, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element_seed(Reader { kept: self.kept })? {
            items.push(item);
        }
        Ok(Json::Array(items))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Json, A::Error> {
        let mut table = serde_json::Map::new();
        while let Some(key) = map.next_key::<String>()? {
            let value = map.next_value_seed(Reader { kept: self.kept })?;
            table.insert(key, value);
        }
        // A date-time, in the text TOML writes it as (`T` between a
        // date and a time), which is all the crate hands over of it.
        // An offset date-time is an instant: of the four kinds it is
        // the one whose text says an offset. The three local forms
        // say none and are that text.
        if table.len() == 1
            && let Some(Json::String(text)) = table.get(DATE_TIME)
        {
            let instant = self.kept.instant(text);
            return Ok(instant.unwrap_or_else(|| Json::String(text.clone())));
        }
        Ok(Json::Object(table))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(text: &str) -> Json {
        read(text, &mut Kept::new()).unwrap()
    }

    /// A document that holds no date-time and no float that is no
    /// finite number is the JSON value it was, the one that value's
    /// own reader makes of it: its keys in the file's order, its
    /// numbers, its tables and its arrays, and a whole number past
    /// 64 signed bits as that reader takes it or refuses it.
    #[test]
    fn a_plain_document_is_the_json_value_it_was() {
        for text in [
            "",
            "name = \"quarb\"\ncount = 3\nok = true\n",
            "zeta = 1\nalpha = 2\nmu = 3\n[omega]\nb = 1\na = 2\n",
            "whole = [0, -7, 9223372036854775807, -9223372036854775808, 0x1F, 0o17, 0b101]\n\
             float = [0.0, -0.0, 1.5, 1e3, 6.02e23, 1_000.5]\n",
            "wide = 18446744073709551615\n",
            "title = \"Iliad\"\nlines = '''\nSing, goddess,\nthe anger'''\nodd = \"\\u00e9\\t\"\n",
            "keeper.name = \"Callimachus\"\nkeeper.since = -260\n\
             door = { side = \"east\", width = 2.5 }\nempty = {}\nnone = []\n",
            "[[shelves]]\nsubject = \"epic\"\nscrolls = [\"Iliad\", \"Odyssey\"]\n\
             [[shelves]]\nsubject = \"lyric\"\nscrolls = []\n[hours.summer]\nopens = \"08:00\"\n",
        ] {
            let before: Json = toml::from_str(text).unwrap();
            assert_eq!(json(text), before, "{text:?}");
            // (the order of the keys, which the equality does not hold)
            assert_eq!(json(text).to_string(), before.to_string(), "{text:?}");
        }
        // what is refused is refused in the same words
        for text in [
            "wider = 18446744073709551616\n",
            "x = 1e999\n",
            "x = [1, 2\n",
            "a = 1\na = 2\n",
        ] {
            let before = toml::from_str::<Json>(text).unwrap_err().to_string();
            let now = read(text, &mut Kept::new()).unwrap_err().to_string();
            assert_eq!(now, before, "{text:?}");
        }
    }

    /// A local date-time, a local date and a local time are scalars,
    /// each the text it is written as, at the root, in a table and
    /// in an array; an offset date-time is no text of the JSON value
    /// (it is kept for the adapter, an instant); and the crate's own
    /// key for a date-time is no part of the document.
    #[test]
    fn a_local_date_or_time_is_the_text_it_is_written_as() {
        let v = json(
            "when = 2026-07-14T10:00:00Z\nstamps = [2026-07-14 10:00:00, 2026-07-15]\n\
             [meta]\ncreated = 1979-05-27\nat = 07:32:00\nlocal = 1979-05-27T07:32:00\n",
        );
        assert_ne!(v["when"], Json::String("2026-07-14T10:00:00Z".into()));
        assert_eq!(v["stamps"][0], Json::String("2026-07-14T10:00:00".into()));
        assert_eq!(v["stamps"][1], Json::String("2026-07-15".into()));
        assert_eq!(v["meta"]["created"], Json::String("1979-05-27".into()));
        assert_eq!(v["meta"]["at"], Json::String("07:32:00".into()));
        assert_eq!(
            v["meta"]["local"],
            Json::String("1979-05-27T07:32:00".into())
        );
        assert!(!v.to_string().contains("$__toml"));
    }

    /// A table a file writes under the crate's own key is read as it
    /// was: taken for a date-time where the key is its only one, and
    /// the table it is where another follows.
    #[test]
    fn a_table_under_the_crates_own_key_reads_as_it_did() {
        assert_eq!(
            json("x = { \"$__toml_private_datetime\" = \"hello\" }\n").to_string(),
            r#"{"x":"hello"}"#
        );
        assert_eq!(
            json("x = { \"$__toml_private_datetime\" = \"hello\", y = 1 }\n").to_string(),
            r#"{"x":{"$__toml_private_datetime":"hello","y":1}}"#
        );
    }
}
