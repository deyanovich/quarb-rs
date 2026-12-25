//! What the JSON value cannot write, on its way to the adapter.
//!
//! YAML and TOML map onto the JSON data model, and their readers
//! hand the adapter a JSON value. Two of their scalars have no word
//! there: a float that is no finite number (`.inf` and `.nan` in
//! YAML, `inf` and `nan` in TOML), and an instant (TOML's offset
//! date-time). The first was read as null and the second as its
//! text. CBOR, a reader of its own, has the one as a float and the
//! other as an instant, and the three formats agree now (the user's
//! rulings AS238 and AS239 of 2026-12-10).
//!
//! A reader keeps such a scalar in a [`Kept`] and writes a stand-in
//! for it in the JSON value. The adapter is built from that value as
//! from any other, the stand-in a text to it, and
//! [`JsonAdapter::restore`] then puts each scalar where its stand-in
//! stands.
//!
//! No text of a document is taken for a stand-in: the reader passes
//! every text through [`Kept::text`], and one that begins as a
//! stand-in does is kept as a scalar itself.
//!
//! A JSON file has none of this. Its reader builds the adapter from
//! the text, keeps nothing, and does not call
//! [`JsonAdapter::restore`]: a text of a `.json` file is that text,
//! whatever it begins with.

use crate::{JsonAdapter, Kind};
use quarb::Value;
use serde_json::Value as Json;

/// What a stand-in begins with, U+0000. The place of its scalar in
/// the [`Kept`] follows, in digits.
const STAND_IN: char = '\u{0}';

/// The scalars of one document that the JSON value cannot write,
/// each at the place its stand-in names.
#[derive(Default)]
pub struct Kept {
    scalars: Vec<Value>,
}

impl Kept {
    /// Nothing kept.
    pub fn new() -> Kept {
        Kept::default()
    }

    /// A float of the document: the JSON number where it is a finite
    /// number, and a stand-in for the float where it is not.
    pub fn float(&mut self, float: f64) -> Json {
        match serde_json::Number::from_f64(float) {
            Some(number) => Json::Number(number),
            None => self.stand_in(Value::Float(float)),
        }
    }

    /// An instant of the document, from the text RFC 3339 writes one
    /// as, its offset with it (`1979-05-27T00:32:00-07:00`): a
    /// stand-in for the instant, which is made as CBOR's tag 0 makes
    /// one of the same text. `None` where the text is no date and
    /// time or says no offset: that is no point of the timeline, and
    /// the reader has it as the text it is.
    pub fn instant(&mut self, text: &str) -> Option<Json> {
        let (secs, nanos, offset_min) = quarb::temporal::parse_iso(text)?;
        offset_min?;
        Some(self.stand_in(Value::Instant {
            secs,
            nanos,
            offset_min,
            calendar: Default::default(),
        }))
    }

    /// A text of the document: the JSON text, and a stand-in for it
    /// where it begins as a stand-in does.
    pub fn text(&mut self, text: String) -> Json {
        match text.starts_with(STAND_IN) {
            true => self.stand_in(Value::Str(text)),
            false => Json::String(text),
        }
    }

    fn stand_in(&mut self, scalar: Value) -> Json {
        self.scalars.push(scalar);
        Json::String(format!("{STAND_IN}{}", self.scalars.len() - 1))
    }

    /// The scalar `text` stands for.
    fn scalar(&self, text: &str) -> Option<&Value> {
        let place: usize = text.strip_prefix(STAND_IN)?.parse().ok()?;
        self.scalars.get(place)
    }

    /// Put the scalar back where `value` is its stand-in, and in a
    /// list of scalars where an item is one. Whether `value` itself
    /// was a stand-in.
    fn put_back(&self, value: &mut Value) -> bool {
        match value {
            Value::Str(text) => match self.scalar(text) {
                Some(scalar) => {
                    *value = scalar.clone();
                    true
                }
                None => false,
            },
            // (the list is shared with nothing yet, and is copied
            // only where it holds a stand-in)
            Value::List(items) => {
                let stands =
                    |item: &Value| matches!(item, Value::Str(t) if self.scalar(t).is_some());
                if items.iter().any(stands) {
                    for item in std::sync::Arc::make_mut(items) {
                        self.put_back(item);
                    }
                }
                false
            }
            _ => false,
        }
    }
}

impl JsonAdapter {
    /// The adapter with each scalar of `kept` where its stand-in
    /// stood: a node's own value, a field, an item, and an item of a
    /// list of scalars, in either reading. With nothing kept the
    /// adapter is as it was built, and nothing in it is looked at.
    ///
    /// A node of a float is a number, as CBOR's is: its value, its
    /// trait and `:::type` are what a finite float's are. A node of an
    /// instant has the instant as its value and keeps the kind it
    /// had as a text: the adapter's kinds have no word for an
    /// instant, where CBOR's node is of the kind `instant`.
    pub fn restore(mut self, kept: Kept) -> JsonAdapter {
        if kept.scalars.is_empty() {
            return self;
        }
        for node in &mut self.nodes {
            if kept.put_back(&mut node.scalar) {
                match node.scalar {
                    Value::Float(_) => node.kind = Kind::Number,
                    // (an instant's node says so, as CBOR's does)
                    Value::Instant { .. } => node.kind = Kind::Instant,
                    _ => {}
                }
            }
            for (_, value) in &mut node.fields {
                kept.put_back(value);
            }
            for (_, value) in &mut node.items {
                kept.put_back(value);
            }
        }
        self
    }
}
