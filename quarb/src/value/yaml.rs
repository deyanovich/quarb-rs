//! The one reader of YAML: a document, or a stream of documents, in
//! the JSON data model (what `quarb-yaml` mounts and `decode(yaml)`
//! answers).
//!
//! A mapping's key is named by the text it is written as, `0x1F`,
//! `True`, `~`, `1.50`, whatever else the file holds; a tag of the
//! file's own (`!scroll Theogony`) is dropped and its value kept;
//! a merge key (`<<: *base`) is applied.
//!
//! A KEY WRITTEN TWICE in one mapping refuses the file (the user's
//! ruling AS245 of 2026-12-10: a YAML mapping's keys are unique, so
//! such a file is no YAML, and refusing is better than keeping one
//! value and dropping the other). Keys are equal as YAML has them
//! equal, by the value the core schema gives each: `0x1F` beside
//! `31` is one key written twice, as `1.0` beside `1.00`, `true`
//! beside `True` and `~` beside `null` are. A merge brings no such
//! key: what the mapping writes itself wins over what it merges.
//!
//! It was three routes, and what a file held beside the key chose
//! among them: a document of text keys went straight into the JSON
//! value, whose map kept the last of two; one with a tag of its own
//! or a key that is no text fell to the parser's own value, which
//! refused, and which also spelled every key by its type (`0x1F`
//! became `31`); and the merge route lost its merge with no word in
//! a file that wrote a key twice anywhere.
//!
//! How it reads. One pass builds the value with the keys as written
//! (`Keys::AsWritten`); a key spelled twice in a mapping that is no
//! number, truth value or null to YAML refuses there. The parser
//! hands a key as its text or as its type, never both, so keys that
//! may be equal under two spellings, or different under one (the
//! text `"31"` beside the number `31`), are only noted, and such a
//! file is read once more with the keys by their type
//! (`Keys::Typed`), which says which it is. Either way the file is
//! refused, the second in a text of its own: a member is named by
//! its key's text, and two keys of one name have one place (the
//! user's ruling AS247 of 2026-12-10). A file whose keys do not
//! look alike pays for one pass. A key that is a list or a mapping
//! has no text to be named by: that file goes to the parser's own
//! value as before, its scalar keys spelled by their type.

use serde::de::{self, DeserializeSeed, EnumAccess, MapAccess, SeqAccess, VariantAccess, Visitor};
use serde_json::Value as Json;
use serde_yaml_ng::Value as Yaml;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fmt;

/// Why a text was not read.
#[derive(Debug)]
pub enum Failure {
    /// A mapping writes a key twice.
    Twice(Twice),
    /// The parser's own refusal.
    Other(serde_yaml_ng::Error),
}

/// A key written twice in one mapping.
#[derive(Debug, Clone, PartialEq)]
pub struct Twice {
    /// The key as it is written, the first time.
    pub key: String,
    /// Its second spelling, where the two differ (`0x1F`, `31`).
    pub other: Option<String>,
    /// The mapping, as a path from the root: `/`, `/epic`.
    pub at: String,
    /// The two values, where the reader held them both.
    pub values: Option<(Json, Json)>,
    /// The two are different keys to YAML, a text and what the same
    /// characters are as a plain scalar, and one name here: what the
    /// plain one is, in the refusal's words (`the number it spells`,
    /// `the boolean it spells`, `null`).
    pub one_name: Option<&'static str>,
    /// Where the mapping begins, as the parser says it, in
    /// parentheses and led by a space: ` (it begins at line 2 column
    /// 1)`; empty where the parser does not say.
    pub place: String,
}

impl fmt::Display for Twice {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Twice { key, place, .. } = self;
        let at = match self.at.as_str() {
            "/" => format!("the mapping at the root{place}"),
            at => format!("the mapping at {at}{place}"),
        };
        match (&self.other, self.one_name) {
            // (the user's ruling AS247 of 2026-12-10: "names cast
            // to strings then refuse duplicate keys". The file is
            // valid YAML, two keys of different types; a member is
            // named by its key's text here, and one mapping has one
            // member for a name. It may be taken up again in 0.80.)
            (_, Some(plain)) => write!(
                f,
                "the keys \"{key}\" and {key} of {at} are two keys in YAML, a text and \
                 {plain}, and one name here: the file is refused; rename one of the two"
            ),
            (Some(other), None) => write!(
                f,
                "the keys '{key}' and '{other}' of {at} are one key in YAML, written twice: \
                 a YAML mapping's keys are unique"
            ),
            (None, None) => write!(
                f,
                "the key '{key}' is written twice in {at}: a YAML mapping's keys are unique"
            ),
        }
    }
}

impl Failure {
    /// The failure as the parser's own error type, for a caller
    /// that reports one.
    pub fn into_error(self) -> serde_yaml_ng::Error {
        match self {
            Failure::Twice(twice) => <serde_yaml_ng::Error as de::Error>::custom(twice),
            Failure::Other(e) => e,
        }
    }
}

/// Read `text`: one document, or the list of the documents of a
/// stream (an empty document is null).
pub fn document(text: &str) -> Result<Json, Failure> {
    let mut value = match one(text) {
        Ok(value) => value,
        // (in the first document of a stream: the path is told from
        // the list of the documents, as for any other of them)
        Err(Failure::Twice(twice)) => {
            return Err(
                match serde_yaml_ng::Deserializer::from_str(text).count() > 1 {
                    true => stream(text).err().unwrap_or(Failure::Twice(twice)),
                    false => Failure::Twice(twice),
                },
            );
        }
        // A shape the reading by names does not take. A key that is
        // a list or a mapping: the parser's own value takes it (and
        // refuses a key written twice itself). A stream of
        // documents: neither takes one, and the root is the list of
        // them. Where that fails too, on a text that holds a
        // separator, the error is its own (the one-document
        // reading's says "more than one document is not supported",
        // which is not so); any other failure is the one-document
        // reading's.
        Err(Failure::Other(_)) => match serde_yaml_ng::from_str::<Yaml>(text) {
            Ok(value) => yaml_to_json(value),
            Err(e) => match stream(text) {
                Ok(docs) if docs.len() > 1 => Json::Array(docs),
                Err(Failure::Twice(twice)) => return Err(Failure::Twice(twice)),
                Err(Failure::Other(several)) if text.lines().any(|l| l.trim_end() == "---") => {
                    return Err(Failure::Other(several));
                }
                _ => return Err(Failure::Other(e)),
            },
        },
    };
    if text.contains("<<") {
        merge_keys(&mut value);
    }
    Ok(value)
}

/// One document.
fn one(text: &str) -> Result<Json, Failure> {
    let met = Met::default();
    let read = |keys| {
        met.mappings.set(0);
        Node { met: &met, keys }.deserialize(serde_yaml_ng::Deserializer::from_str(text))
    };
    let value = read(Keys::AsWritten).map_err(|e| met.failure(e))?;
    if !met.alike.borrow().is_empty() {
        let typed = read(Keys::Typed);
        met.settle(typed)?;
    }
    Ok(value)
}

/// The documents of a stream.
fn stream(text: &str) -> Result<Vec<Json>, Failure> {
    let met = Met::default();
    let read = |keys| -> Result<Vec<Json>, serde_yaml_ng::Error> {
        met.mappings.set(0);
        serde_yaml_ng::Deserializer::from_str(text)
            .enumerate()
            .map(|(i, doc)| {
                // (a document's place in the list is the head of
                // every path in it)
                met.path.borrow_mut().clear();
                met.path.borrow_mut().push(Seg::Item(i + 1));
                Node { met: &met, keys }.deserialize(doc)
            })
            .collect()
    };
    let docs = match read(Keys::AsWritten) {
        Ok(docs) => docs,
        Err(e) => match met.failure(e) {
            Failure::Twice(twice) => return Err(Failure::Twice(twice)),
            // (a document with a key that is no scalar: the stream
            // by the parser's own value, as it was read)
            Failure::Other(_) => {
                use serde::Deserialize;
                return serde_yaml_ng::Deserializer::from_str(text)
                    .map(|doc| Yaml::deserialize(doc).map(yaml_to_json))
                    .collect::<Result<Vec<Json>, _>>()
                    .map_err(Failure::Other);
            }
        },
    };
    if !met.alike.borrow().is_empty() {
        let typed = read(Keys::Typed).map(|_| Json::Null);
        met.settle(typed)?;
    }
    Ok(docs)
}

/// How a mapping's keys are read: each by the text it is written as
/// (the reading that is kept), or by its type (the reading that says
/// whether two keys are equal to YAML).
#[derive(Clone, Copy, PartialEq)]
enum Keys {
    AsWritten,
    Typed,
}

/// Two keys of one mapping that resolve alike as plain scalars: one
/// key under two spellings, or under one spelling two keys or one.
struct Alike {
    /// The mapping, by its place among the mappings of the text in
    /// the order they are met: the two readings count alike.
    mapping: usize,
    at: String,
    first: String,
    second: String,
    values: Option<(Json, Json)>,
}

/// A step of the path a reading stands on: a mapping's key, lent to
/// the path while its value is read and taken back after (no name is
/// copied for a path that is told only in a refusal), or a list's
/// item by its ordinal.
enum Seg {
    Key(String),
    Item(usize),
}

/// What a reading met besides the value.
#[derive(Default)]
struct Met {
    /// Where the reading stands: the steps from the root.
    path: RefCell<Vec<Seg>>,
    /// The pairs the reading by type has to settle.
    alike: RefCell<Vec<Alike>>,
    /// The key written twice that ended the reading.
    twice: RefCell<Option<Twice>>,
    /// The mapping where the reading by type met one key twice.
    twice_in: Cell<Option<usize>>,
    /// The mappings met so far.
    mappings: Cell<usize>,
}

impl Met {
    fn at(&self) -> String {
        let path = self.path.borrow();
        match path.is_empty() {
            true => "/".to_string(),
            false => path
                .iter()
                .map(|step| match step {
                    Seg::Key(name) => format!("/{name}"),
                    Seg::Item(ordinal) => format!("/{ordinal}"),
                })
                .collect(),
        }
    }

    /// The failure a reading ended with: the key written twice that
    /// it refused for, or the parser's own.
    fn failure(&self, e: serde_yaml_ng::Error) -> Failure {
        match self.twice.borrow_mut().take() {
            Some(mut twice) => {
                twice.place = place_of(&e);
                Failure::Twice(twice)
            }
            None => Failure::Other(e),
        }
    }

    /// What the reading by type says of the pairs that looked alike.
    fn settle(&self, typed: Result<Json, serde_yaml_ng::Error>) -> Result<(), Failure> {
        let alike = self.alike.borrow();
        match typed {
            // No key is written twice as YAML has it. A pair under
            // one spelling is then two different keys, a text and
            // the value its characters spell, with one name between
            // them.
            Ok(_) => match alike.iter().find(|a| a.first == a.second) {
                Some(pair) => Err(Failure::Twice(Twice {
                    key: pair.first.clone(),
                    other: None,
                    at: pair.at.clone(),
                    values: pair.values.clone(),
                    one_name: Some(match plain_value(&pair.first) {
                        Some(Yaml::Bool(_)) => "the boolean it spells",
                        Some(Yaml::Null) => "null",
                        _ => "the number it spells",
                    }),
                    place: String::new(),
                })),
                None => Ok(()),
            },
            Err(e) => {
                let pair = self
                    .twice_in
                    .take()
                    .and_then(|mapping| alike.iter().find(|a| a.mapping == mapping));
                let Some(pair) = pair else {
                    return Err(Failure::Other(e));
                };
                Err(Failure::Twice(Twice {
                    key: pair.first.clone(),
                    other: (pair.first != pair.second).then(|| pair.second.clone()),
                    at: pair.at.clone(),
                    values: pair.values.clone(),
                    one_name: None,
                    place: place_of(&e),
                }))
            }
        }
    }
}

/// Where the parser stood when a reading ended in a mapping: the
/// mapping's first line, which is what it marks for a refusal raised
/// while a mapping is read. Nothing where it does not say.
fn place_of(e: &serde_yaml_ng::Error) -> String {
    e.location()
        .map(|l| format!(" (it begins at line {} column {})", l.line(), l.column()))
        .unwrap_or_default()
}

/// The value a key's text has as a plain scalar, where it is a
/// number, a truth value or null to YAML; `None` for a text (and
/// for whatever is not looked at: a key is a word nearly always, and
/// only a text that may be one of the three is handed to the
/// parser).
fn plain_value(key: &str) -> Option<Yaml> {
    let may_be = match key.as_bytes().first() {
        None => true,
        Some(b) => {
            b.is_ascii_digit()
                || matches!(b, b'+' | b'-' | b'.' | b'~')
                || ["null", "true", "false"]
                    .iter()
                    .any(|w| key.eq_ignore_ascii_case(w))
        }
    };
    if !may_be || key.len() > 64 || key.contains(['\n', ':', '#', ' ']) {
        return None;
    }
    match serde_yaml_ng::from_str::<Yaml>(key) {
        Ok(value @ (Yaml::Null | Yaml::Bool(_) | Yaml::Number(_))) => Some(value),
        _ => None,
    }
}

/// One node of a document, read into the JSON data model.
#[derive(Clone, Copy)]
struct Node<'m> {
    met: &'m Met,
    keys: Keys,
}

impl<'de> DeserializeSeed<'de> for Node<'_> {
    type Value = Json;
    fn deserialize<D: de::Deserializer<'de>>(self, d: D) -> Result<Json, D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Node<'_> {
    type Value = Json;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a YAML value")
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
    fn visit_i128<E: de::Error>(self, v: i128) -> Result<Json, E> {
        i64::try_from(v)
            .map(|n| Json::Number(n.into()))
            .map_err(|_| E::custom("a whole number out of range"))
    }
    fn visit_u128<E: de::Error>(self, v: u128) -> Result<Json, E> {
        u64::try_from(v)
            .map(|n| Json::Number(n.into()))
            .map_err(|_| E::custom("a whole number out of range"))
    }
    // (a float that is no finite number is null, as the JSON value's
    // own reader had it)
    fn visit_f64<E>(self, v: f64) -> Result<Json, E> {
        Ok(serde_json::Number::from_f64(v).map_or(Json::Null, Json::Number))
    }
    fn visit_str<E>(self, v: &str) -> Result<Json, E> {
        Ok(Json::String(v.to_owned()))
    }
    fn visit_string<E>(self, v: String) -> Result<Json, E> {
        Ok(Json::String(v))
    }
    fn visit_unit<E>(self) -> Result<Json, E> {
        Ok(Json::Null)
    }
    fn visit_none<E>(self) -> Result<Json, E> {
        Ok(Json::Null)
    }
    fn visit_some<D: de::Deserializer<'de>>(self, d: D) -> Result<Json, D::Error> {
        d.deserialize_any(self)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Json, A::Error> {
        let mut items = Vec::new();
        loop {
            // (an item's name counts from one, as its node's does)
            self.met.path.borrow_mut().push(Seg::Item(items.len() + 1));
            let item = seq.next_element_seed(self);
            self.met.path.borrow_mut().pop();
            match item? {
                Some(item) => items.push(item),
                None => break,
            }
        }
        Ok(Json::Array(items))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Json, A::Error> {
        let mapping = self.met.mappings.get();
        self.met.mappings.set(mapping + 1);
        let mut out = serde_json::Map::new();
        // the keys of this mapping that are a number, a truth value
        // or null as plain scalars, each with its spelling
        let mut plain: HashMap<Yaml, String> = HashMap::new();
        // the keys by their type, in the reading that settles
        let mut typed: HashSet<Yaml> = HashSet::new();
        while let Some(key) = map.next_key_seed(Key(self))? {
            // (the reading by names has the key as its text; the one
            // by type keeps the key and reads under no name)
            let (name, key) = match (self.keys, key) {
                (Keys::AsWritten, Yaml::String(name)) => (name, None),
                (_, key) => (String::new(), Some(key)),
            };
            self.met.path.borrow_mut().push(Seg::Key(name));
            let value = map.next_value_seed(self);
            let name = match self.met.path.borrow_mut().pop() {
                Some(Seg::Key(name)) => name,
                _ => String::new(),
            };
            let value = value?;
            if let Some(key) = key {
                if !typed.insert(key) {
                    self.met.twice_in.set(Some(mapping));
                    return Err(de::Error::custom("a key written twice"));
                }
                continue;
            }
            let as_plain = plain_value(&name);
            if let Some(was) = out.get(&name) {
                match as_plain {
                    // a word spelled twice is one key twice, quoted
                    // or not
                    None => {
                        *self.met.twice.borrow_mut() = Some(Twice {
                            key: name,
                            other: None,
                            at: self.met.at(),
                            values: Some((was.clone(), value)),
                            one_name: None,
                            place: String::new(),
                        });
                        return Err(de::Error::custom("a key written twice"));
                    }
                    // `31` twice, or the text "31" beside the number
                    Some(_) => self.met.alike.borrow_mut().push(Alike {
                        mapping,
                        at: self.met.at(),
                        first: name.clone(),
                        second: name.clone(),
                        values: Some((was.clone(), value.clone())),
                    }),
                }
            } else if let Some(as_plain) = as_plain {
                if let Some(first) = plain.get(&as_plain) {
                    self.met.alike.borrow_mut().push(Alike {
                        mapping,
                        at: self.met.at(),
                        first: first.clone(),
                        second: name.clone(),
                        values: out.get(first).map(|was| (was.clone(), value.clone())),
                    });
                }
                plain.entry(as_plain).or_insert_with(|| name.clone());
            }
            out.insert(name, value);
        }
        Ok(Json::Object(out))
    }
    // A tagged node (`!scroll Theogony`): the JSON model has no tag,
    // so the value under it.
    fn visit_enum<A: EnumAccess<'de>>(self, data: A) -> Result<Json, A::Error> {
        let (_tag, value) = data.variant::<String>()?;
        value.newtype_variant_seed(self)
    }
}

/// A mapping's key: the text it is written as, a `Yaml::String`
/// whatever it spells, or the value of its type.
struct Key<'m>(Node<'m>);

impl<'de> DeserializeSeed<'de> for Key<'_> {
    type Value = Yaml;
    fn deserialize<D: de::Deserializer<'de>>(self, d: D) -> Result<Yaml, D::Error> {
        match self.0.keys {
            Keys::AsWritten => d.deserialize_str(self),
            Keys::Typed => d.deserialize_any(self),
        }
    }
}

impl<'de> Visitor<'de> for Key<'_> {
    type Value = Yaml;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a mapping's key that is a scalar")
    }
    fn visit_str<E>(self, v: &str) -> Result<Yaml, E> {
        Ok(Yaml::String(v.to_owned()))
    }
    fn visit_string<E>(self, v: String) -> Result<Yaml, E> {
        Ok(Yaml::String(v))
    }
    fn visit_bool<E>(self, v: bool) -> Result<Yaml, E> {
        Ok(Yaml::Bool(v))
    }
    fn visit_i64<E>(self, v: i64) -> Result<Yaml, E> {
        Ok(Yaml::Number(v.into()))
    }
    fn visit_u64<E>(self, v: u64) -> Result<Yaml, E> {
        Ok(Yaml::Number(v.into()))
    }
    fn visit_f64<E>(self, v: f64) -> Result<Yaml, E> {
        Ok(Yaml::Number(v.into()))
    }
    fn visit_unit<E>(self) -> Result<Yaml, E> {
        Ok(Yaml::Null)
    }
    fn visit_enum<A: EnumAccess<'de>>(self, data: A) -> Result<Yaml, A::Error> {
        let (_tag, value) = data.variant::<String>()?;
        value.newtype_variant_seed(self)
    }
}

/// Apply the merge keys of `value`, at any depth, and say whether
/// one was applied (<https://yaml.org/type/merge.html>; the user's
/// ruling AS237 of 2026-12-10): `<<` over a mapping, or over a list
/// of mappings, the earlier of which wins, gives its keys to the
/// mapping that holds it, whose own keys win, and the key is gone.
/// A `<<` over anything else is no merge key and stays the key it
/// is, so one such key does not keep the rest of a document from
/// being merged.
pub fn merge_keys(value: &mut Json) -> bool {
    match value {
        Json::Object(mapping) => {
            let sources: Option<Vec<serde_json::Map<String, Json>>> = match mapping.get("<<") {
                Some(Json::Object(m)) => Some(vec![m.clone()]),
                Some(Json::Array(items)) if !items.is_empty() => items
                    .iter()
                    .map(|i| match i {
                        Json::Object(m) => Some(m.clone()),
                        _ => None,
                    })
                    .collect(),
                _ => None,
            };
            let mut any = false;
            if let Some(sources) = sources {
                // (in place: the keys written after it keep their
                // order, the merged ones follow)
                mapping.shift_remove("<<");
                for source in sources {
                    // A source's own merge keys first: an alias is
                    // a copy of what its anchor was written as, so
                    // `<<: *mid` holds `mid` with its `<<` still a
                    // key, and that key came over with the rest.
                    let mut source = Json::Object(source);
                    merge_keys(&mut source);
                    let Json::Object(source) = source else {
                        continue;
                    };
                    for (k, v) in source {
                        mapping.entry(k).or_insert(v);
                    }
                }
                any = true;
            }
            for v in mapping.values_mut() {
                any |= merge_keys(v);
            }
            any
        }
        Json::Array(items) => {
            let mut any = false;
            for v in items.iter_mut() {
                any |= merge_keys(v);
            }
            any
        }
        _ => false,
    }
}

/// A value of the parser's own model in the JSON data model, a key
/// that is no text spelled by its type (the reading of a file with
/// a key that is a list or a mapping).
pub fn yaml_to_json(value: Yaml) -> Json {
    match value {
        Yaml::Null => Json::Null,
        Yaml::Bool(b) => Json::Bool(b),
        Yaml::Number(n) => {
            // signed, else unsigned, else float, as the parser hands
            // a number to a reader
            let num = if let Some(i) = n.as_i64() {
                Some(serde_json::Number::from(i))
            } else if let Some(u) = n.as_u64() {
                Some(serde_json::Number::from(u))
            } else {
                n.as_f64().and_then(serde_json::Number::from_f64)
            };
            num.map_or(Json::Null, Json::Number)
        }
        Yaml::String(s) => Json::String(s),
        Yaml::Sequence(items) => Json::Array(items.into_iter().map(yaml_to_json).collect()),
        Yaml::Mapping(map) => Json::Object(
            map.into_iter()
                .map(|(k, v)| (yaml_key_to_string(k), yaml_to_json(v)))
                .collect(),
        ),
        Yaml::Tagged(tagged) => yaml_to_json(tagged.value),
    }
}

/// A key of the parser's own model as the text JSON keys are.
pub fn yaml_key_to_string(key: Yaml) -> String {
    match key {
        Yaml::String(s) => s,
        Yaml::Bool(b) => b.to_string(),
        Yaml::Number(n) => n.to_string(),
        Yaml::Null => "null".to_string(),
        // (a key that is a list or a mapping, as YAML writes it)
        other => serde_yaml_ng::to_string(&other)
            .map(|s| s.trim_end().to_string())
            .unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> String {
        match document(text) {
            Ok(value) => value.to_string(),
            Err(Failure::Twice(twice)) => format!("TWICE: {twice}"),
            Err(Failure::Other(e)) => format!("OTHER: {e}"),
        }
    }

    /// A key written twice refuses, on the route of a plain file, of
    /// one with a tag of its own, and of a stream; the path names
    /// the mapping.
    #[test]
    fn a_key_written_twice_refuses_on_every_route() {
        let twice = "TWICE: the key 'shelf' is written twice in the mapping at the root (it \
                     begins at line 1 column 1): a YAML mapping's keys are unique";
        assert_eq!(read("shelf: epic\nshelf: lyric\n"), twice);
        assert_eq!(
            read("scroll: !scroll Theogony\nshelf: epic\nshelf: lyric\n"),
            twice
        );
        assert_eq!(
            read("a: 1\n---\nshelves:\n  - room: east\n    room: west\n"),
            "TWICE: the key 'room' is written twice in the mapping at /2/shelves/1 (it begins \
             at line 4 column 5): a YAML mapping's keys are unique"
        );
        let Err(Failure::Twice(t)) = document("title: Iliad\ntitle: Odyssey\n") else {
            panic!("read");
        };
        assert_eq!(t.key, "title");
        assert_eq!(
            t.values,
            Some((Json::String("Iliad".into()), Json::String("Odyssey".into())))
        );
    }

    /// Keys are equal as YAML has them equal; a text beside the
    /// plain scalar of other characters is another key, and beside
    /// the one of the same characters it is another key under one
    /// name.
    #[test]
    fn keys_are_compared_by_their_value_and_named_by_their_spelling() {
        assert!(read("0x1F: a\n31: b\n").starts_with(
            "TWICE: the keys '0x1F' and '31' of the mapping at the root (it begins at line 1 \
             column 1) are one key in YAML, written twice"
        ));
        assert!(read("~: a\nnull: b\n").starts_with("TWICE: the keys '~' and 'null'"));
        assert_eq!(read("0x1F: a\n\"31\": b\n"), r#"{"0x1F":"a","31":"b"}"#);
        assert_eq!(
            read("\"31\": a\n31: b\n"),
            "TWICE: the keys \"31\" and 31 of the mapping at the root are two keys in YAML, a \
             text and the number it spells, and one name here: the file is refused; rename one \
             of the two"
        );
        // as written, whatever else the file holds
        assert_eq!(
            read("scroll: !scroll Theogony\n0x1F: a\nTrue: b\n~: c\n"),
            r#"{"scroll":"Theogony","0x1F":"a","True":"b","~":"c"}"#
        );
        // a key that is a list: the parser's own value, as it was
        assert_eq!(
            read("[1, 2]: pair\n0x1F: a\n"),
            r#"{"- 1\n- 2":"pair","31":"a"}"#
        );
    }

    /// A merge key is applied, through a source that merges itself,
    /// and what the mapping writes itself wins without being a key
    /// written twice; a stream is the list of its documents.
    #[test]
    fn merge_keys_and_streams() {
        assert_eq!(
            read("base: &b\n  room: east\nmid: &m\n  <<: *b\n  room: west\nepic:\n  <<: *m\n"),
            r#"{"base":{"room":"east"},"mid":{"room":"west"},"epic":{"room":"west"}}"#
        );
        assert_eq!(read("a: 1\n---\nb: 2\n"), r#"[{"a":1},{"b":2}]"#);
        assert_eq!(read("---\na: 1\n"), r#"{"a":1}"#);
        assert_eq!(read(""), "null");
        assert!(read("a: [1\n").starts_with("OTHER: "));
    }
}
