//! The one reader of YAML: a document, or a stream of documents, in
//! the JSON data model (what `quarb-yaml` mounts and `decode(yaml)`
//! answers), and a text's header with the values YAML gives them
//! ([`single`]).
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
//! look alike pays for one pass.
//!
//! A key that is a list or a mapping is no text the parser hands,
//! and the first pass ends on it. A pass over the keys alone
//! (`Keys::Kinds`) then finds which keys those are, and the reading
//! by names is made again with each of them named as YAML writes it
//! (`- 1\n- 2`). Every other key of such a file is named as it is
//! written and refused where it is written twice, as in any file.
//! (That file went to the parser's own value, which spelled every
//! key by its type and kept the last of two keys of one name: the
//! review of 2026-12-17, values W3 and R3.)
//!
//! A merge key is the plain scalar `<<`. Written in quotes, `"<<"`
//! or `'<<'`, it is a text like any other and names a member (values
//! B5: it was merged, and the member was gone). The parser hands a
//! key's text with no word of how it is written. It lends the text
//! from the source where it can, which is always so for a plain
//! scalar of one line, so the reading looks at the source on either
//! side of what it was lent (`Met::plain_in_source`). The merge is
//! applied by the reading, mapping by mapping, when a mapping's own
//! keys are all read.
//!
//! One reading builds either of two models (`Model`): the JSON data
//! model, and the parser's own value, which keeps what the JSON
//! model has no place for (a float that is no finite number), for a
//! header ([`single`]) and for a document or a stream
//! ([`document_typed`]). The keys, the merge and the refusals are
//! the reading's and the same under both.

use serde::de::{
    self, Deserialize, DeserializeSeed, EnumAccess, MapAccess, SeqAccess, VariantAccess, Visitor,
};
use serde_json::Value as Json;
use serde_yaml_ng::Value as Yaml;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::marker::PhantomData;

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
    read(text)
}

/// [`document`] with the values YAML gives them, in the parser's own
/// value, as [`single`] reads a header: a float that is no finite
/// number (`.inf`, `-.inf`, `.nan`) is kept, where the JSON value
/// has null for it. A reader that has a place for such a float
/// reads the text here: the mount of a file does, where the float
/// is a float as CBOR reads one (the user's ruling AS238 of
/// 2026-12-10). The keys, the merge, the stream and the refusals
/// are [`document`]'s.
pub fn document_typed(text: &str) -> Result<Yaml, Failure> {
    read(text)
}

/// One document, or the list of the documents of a stream, in the
/// model `M`.
fn read<M: Model>(text: &str) -> Result<M, Failure> {
    match one::<M>(text) {
        Ok(value) => Ok(value),
        // (in the first document of a stream: the path is told from
        // the list of the documents, as for any other of them)
        Err(Failure::Twice(twice)) => Err(
            match serde_yaml_ng::Deserializer::from_str(text).count() > 1 {
                true => stream::<M>(text).err().unwrap_or(Failure::Twice(twice)),
                false => Failure::Twice(twice),
            },
        ),
        // A stream of documents: the reading of one takes none, and
        // the root is the list of them. Where that fails too, on a
        // text that holds a separator, the error is its own (the
        // one-document reading's says "more than one document is
        // not supported", which is not so); any other failure is
        // the one-document reading's.
        Err(Failure::Other(e)) => match stream::<M>(text) {
            Ok(docs) if docs.len() > 1 => Ok(M::list(docs)),
            Err(Failure::Twice(twice)) => Err(Failure::Twice(twice)),
            Err(Failure::Other(several)) if text.lines().any(|l| l.trim_end() == "---") => {
                Err(Failure::Other(several))
            }
            _ => Err(Failure::Other(e)),
        },
    }
}

/// One document with the values YAML gives them, in the parser's own
/// value (a text's header): a float that is no finite number is
/// kept, which the JSON model has no place for. The keys are the
/// reading's, as in [`document`]: every one a text, named as it is
/// written; a merge key applied; a key written twice the refusal.
pub fn single(text: &str) -> Result<Yaml, Failure> {
    one::<Yaml>(text)
}

/// One document.
fn one<M: Model>(text: &str) -> Result<M, Failure> {
    let met = Met::over(text);
    met.readings(|keys| {
        Node::<M>::of(&met, keys).deserialize(serde_yaml_ng::Deserializer::from_str(text))
    })
}

/// The documents of a stream.
fn stream<M: Model>(text: &str) -> Result<Vec<M>, Failure> {
    let met = Met::over(text);
    met.readings(|keys| {
        serde_yaml_ng::Deserializer::from_str(text)
            .enumerate()
            .map(|(i, doc)| {
                // (a document's place in the list is the head of
                // every path in it)
                met.path.borrow_mut().clear();
                met.path.borrow_mut().push(Seg::Item(i + 1));
                Node::<M>::of(&met, keys).deserialize(doc)
            })
            .collect()
    })
}

/// How a mapping's keys are read: each by the text it is written as
/// (the reading that is kept), by its type (the reading that says
/// whether two keys are equal to YAML), or looked at alone for the
/// ones that are a list or a mapping (the reading that lets the one
/// by names take such a key).
#[derive(Clone, Copy, PartialEq)]
enum Keys {
    AsWritten,
    Typed,
    Kinds,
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
struct Met<'t> {
    /// The text read, which the parser lends a key's text from.
    source: &'t str,
    /// The keys that are a list or a mapping, each by its mapping
    /// and its ordinal among that mapping's keys.
    structures: RefCell<HashSet<(usize, usize)>>,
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

impl<'t> Met<'t> {
    fn over(source: &'t str) -> Self {
        Met {
            source,
            structures: RefCell::default(),
            path: RefCell::default(),
            alike: RefCell::default(),
            twice: RefCell::default(),
            twice_in: Cell::default(),
            mappings: Cell::default(),
        }
    }

    /// Read the text by names. `read` is one reading of it under the
    /// keys it is handed, and is called once for a text whose keys
    /// are scalars no two of which look alike.
    fn readings<T>(
        &self,
        read: impl Fn(Keys) -> Result<T, serde_yaml_ng::Error>,
    ) -> Result<T, Failure> {
        let begin = |keys: Keys| {
            self.mappings.set(0);
            if keys == Keys::AsWritten {
                self.alike.borrow_mut().clear();
            }
            read(keys)
        };
        let value = match begin(Keys::AsWritten) {
            Ok(value) => value,
            Err(e) => match self.failure(e) {
                Failure::Twice(twice) => return Err(Failure::Twice(twice)),
                // It may have ended on a key that is a list or a
                // mapping: the reading over the keys alone finds
                // those, and the reading by names is made again.
                Failure::Other(e) => {
                    let kinds = begin(Keys::Kinds);
                    if self.structures.borrow().is_empty() {
                        return Err(Failure::Other(e));
                    }
                    // (a text that fails past such a key fails in
                    // the words of that failure)
                    kinds.map_err(Failure::Other)?;
                    begin(Keys::AsWritten).map_err(|e| self.failure(e))?
                }
            },
        };
        if !self.alike.borrow().is_empty() {
            self.settle(begin(Keys::Typed).map(drop))?;
        }
        Ok(value)
    }

    /// Whether a key's text, lent by the parser from the source, is
    /// written there as a plain scalar. A quoted scalar is lent
    /// without its quotes, which stand on either side of it, and a
    /// plain one ends at a `:`, a space, a line's end or a flow
    /// mark, never at a quote.
    fn plain_in_source(&self, lent: &str) -> bool {
        let source = self.source.as_bytes();
        let from = (lent.as_ptr() as usize).wrapping_sub(source.as_ptr() as usize);
        let Some(to) = from
            .checked_add(lent.len())
            .filter(|to| *to <= source.len())
        else {
            return false;
        };
        let quote = |at: Option<usize>| {
            at.and_then(|at| source.get(at))
                .is_some_and(|b| matches!(b, b'"' | b'\''))
        };
        !(quote(from.checked_sub(1)) && quote(Some(to)))
    }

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
    fn settle(&self, typed: Result<(), serde_yaml_ng::Error>) -> Result<(), Failure> {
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

/// What a reading builds.
trait Model: Clone + Sized {
    /// A mapping while it is read: its members by name, in order.
    type Map: Default;

    fn null() -> Self;
    fn truth(v: bool) -> Self;
    fn whole(v: i64) -> Self;
    fn natural(v: u64) -> Self;
    fn float(v: f64) -> Self;
    fn text(v: String) -> Self;
    fn list(items: Vec<Self>) -> Self;
    fn mapping(map: Self::Map) -> Self;

    fn get<'a>(map: &'a Self::Map, name: &str) -> Option<&'a Self>;
    /// Set `name`: last in the order where it is new, in its place
    /// where it is there.
    fn set(map: &mut Self::Map, name: String, value: Self);
    fn entries(map: Self::Map) -> impl Iterator<Item = (String, Self)>;

    /// Whether the value is what a merge key takes: a mapping, or a
    /// list that holds mappings and nothing else, and one at least
    /// (<https://yaml.org/type/merge.html>; the user's ruling AS237
    /// of 2026-12-10). A `<<` over anything else is no merge key
    /// and stays the key it is.
    fn merges(&self) -> bool;
    /// The mappings of such a value, the earlier of which wins.
    fn sources(self) -> Vec<Self::Map>;

    /// The value as a refusal shows it.
    fn shown(&self) -> Json;
}

impl Model for Json {
    type Map = serde_json::Map<String, Json>;

    fn null() -> Json {
        Json::Null
    }
    fn truth(v: bool) -> Json {
        Json::Bool(v)
    }
    fn whole(v: i64) -> Json {
        Json::Number(v.into())
    }
    fn natural(v: u64) -> Json {
        Json::Number(v.into())
    }
    // (a float that is no finite number is null, as the JSON value's
    // own reader had it)
    fn float(v: f64) -> Json {
        serde_json::Number::from_f64(v).map_or(Json::Null, Json::Number)
    }
    fn text(v: String) -> Json {
        Json::String(v)
    }
    fn list(items: Vec<Json>) -> Json {
        Json::Array(items)
    }
    fn mapping(map: Self::Map) -> Json {
        Json::Object(map)
    }
    fn get<'a>(map: &'a Self::Map, name: &str) -> Option<&'a Json> {
        map.get(name)
    }
    fn set(map: &mut Self::Map, name: String, value: Json) {
        map.insert(name, value);
    }
    fn entries(map: Self::Map) -> impl Iterator<Item = (String, Json)> {
        map.into_iter()
    }
    fn merges(&self) -> bool {
        match self {
            Json::Object(_) => true,
            Json::Array(items) => !items.is_empty() && items.iter().all(Json::is_object),
            _ => false,
        }
    }
    fn sources(self) -> Vec<Self::Map> {
        match self {
            Json::Object(map) => vec![map],
            Json::Array(items) => items
                .into_iter()
                .filter_map(|item| match item {
                    Json::Object(map) => Some(map),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    }
    fn shown(&self) -> Json {
        self.clone()
    }
}

impl Model for Yaml {
    type Map = serde_yaml_ng::Mapping;

    fn null() -> Yaml {
        Yaml::Null
    }
    fn truth(v: bool) -> Yaml {
        Yaml::Bool(v)
    }
    fn whole(v: i64) -> Yaml {
        Yaml::Number(v.into())
    }
    fn natural(v: u64) -> Yaml {
        Yaml::Number(v.into())
    }
    fn float(v: f64) -> Yaml {
        Yaml::Number(v.into())
    }
    fn text(v: String) -> Yaml {
        Yaml::String(v)
    }
    fn list(items: Vec<Yaml>) -> Yaml {
        Yaml::Sequence(items)
    }
    fn mapping(map: Self::Map) -> Yaml {
        Yaml::Mapping(map)
    }
    fn get<'a>(map: &'a Self::Map, name: &str) -> Option<&'a Yaml> {
        map.get(name)
    }
    fn set(map: &mut Self::Map, name: String, value: Yaml) {
        map.insert(Yaml::String(name), value);
    }
    fn entries(map: Self::Map) -> impl Iterator<Item = (String, Yaml)> {
        map.into_iter()
            .map(|(key, value)| (yaml_key_to_string(key), value))
    }
    fn merges(&self) -> bool {
        match self {
            Yaml::Mapping(_) => true,
            Yaml::Sequence(items) => !items.is_empty() && items.iter().all(Yaml::is_mapping),
            _ => false,
        }
    }
    fn sources(self) -> Vec<Self::Map> {
        match self {
            Yaml::Mapping(map) => vec![map],
            Yaml::Sequence(items) => items
                .into_iter()
                .filter_map(|item| match item {
                    Yaml::Mapping(map) => Some(map),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    }
    fn shown(&self) -> Json {
        yaml_to_json(self.clone())
    }
}

/// A whole number past 64 bits, refused in the words the parser's
/// own value has for it, which are what a mount has said of such a
/// file (the rule for the number is left to 0.80 by the user's
/// ruling of 2026-12-16).
fn wide<E: de::Error>(number: String) -> E {
    E::invalid_type(de::Unexpected::Other(&number), &"any YAML value")
}

/// One node of a document, read into the model `M`.
struct Node<'m, M> {
    met: &'m Met<'m>,
    keys: Keys,
    model: PhantomData<fn() -> M>,
}

impl<'m, M> Node<'m, M> {
    fn of(met: &'m Met<'m>, keys: Keys) -> Self {
        Node {
            met,
            keys,
            model: PhantomData,
        }
    }
}

impl<M> Clone for Node<'_, M> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<M> Copy for Node<'_, M> {}

impl<'de, M: Model> DeserializeSeed<'de> for Node<'_, M> {
    type Value = M;
    fn deserialize<D: de::Deserializer<'de>>(self, d: D) -> Result<M, D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de, M: Model> Visitor<'de> for Node<'_, M> {
    type Value = M;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a YAML value")
    }
    fn visit_bool<E>(self, v: bool) -> Result<M, E> {
        Ok(M::truth(v))
    }
    fn visit_i64<E>(self, v: i64) -> Result<M, E> {
        Ok(M::whole(v))
    }
    fn visit_u64<E>(self, v: u64) -> Result<M, E> {
        Ok(M::natural(v))
    }
    fn visit_i128<E: de::Error>(self, v: i128) -> Result<M, E> {
        i64::try_from(v)
            .map(M::whole)
            .map_err(|_| wide(format!("integer `{v}` as i128")))
    }
    fn visit_u128<E: de::Error>(self, v: u128) -> Result<M, E> {
        u64::try_from(v)
            .map(M::natural)
            .map_err(|_| wide(format!("integer `{v}` as u128")))
    }
    fn visit_f64<E>(self, v: f64) -> Result<M, E> {
        Ok(M::float(v))
    }
    fn visit_str<E>(self, v: &str) -> Result<M, E> {
        Ok(M::text(v.to_owned()))
    }
    fn visit_string<E>(self, v: String) -> Result<M, E> {
        Ok(M::text(v))
    }
    fn visit_unit<E>(self) -> Result<M, E> {
        Ok(M::null())
    }
    fn visit_none<E>(self) -> Result<M, E> {
        Ok(M::null())
    }
    fn visit_some<D: de::Deserializer<'de>>(self, d: D) -> Result<M, D::Error> {
        d.deserialize_any(self)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<M, A::Error> {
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
        Ok(M::list(items))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<M, A::Error> {
        let met = self.met;
        let mapping = met.mappings.get();
        met.mappings.set(mapping + 1);
        let mut out = M::Map::default();
        // the keys of this mapping that are a number, a truth value
        // or null as plain scalars, each with its spelling
        let mut plain: HashMap<Yaml, String> = HashMap::new();
        // the keys by their type, in the reading that settles
        let mut typed: HashSet<Yaml> = HashSet::new();
        // the value under this mapping's merge key, whose keys the
        // mapping takes when its own are all read
        let mut merge: Option<M> = None;
        let mut nth = 0;
        loop {
            let key = Key {
                met,
                keys: self.keys,
                place: (mapping, nth),
            };
            let Some(key) = map.next_key_seed(key)? else {
                break;
            };
            nth += 1;
            // (the reading by names has the key as its text, a list
            // or a mapping as YAML writes it; the two others keep
            // the key and read under no name)
            let (name, written_plain, key) = match (self.keys, key) {
                (Keys::AsWritten, KeyRead::Text { name, plain }) => (name, plain, None),
                (Keys::AsWritten, KeyRead::Typed(key)) => (yaml_key_to_string(key), false, None),
                (_, KeyRead::Typed(key)) => (String::new(), false, Some(key)),
                (_, KeyRead::Text { name, .. }) => (String::new(), false, Some(Yaml::String(name))),
            };
            met.path.borrow_mut().push(Seg::Key(name));
            let value = map.next_value_seed(self);
            let name = match met.path.borrow_mut().pop() {
                Some(Seg::Key(name)) => name,
                _ => String::new(),
            };
            let value = value?;
            if let Some(key) = key {
                if self.keys == Keys::Typed && !typed.insert(key) {
                    met.twice_in.set(Some(mapping));
                    return Err(de::Error::custom("a key written twice"));
                }
                continue;
            }
            let as_plain = plain_value(&name);
            // (the merge key is a key of the mapping as any other
            // is, for a second `<<`, in quotes or in none)
            let was = match (&merge, name == "<<") {
                (Some(held), true) => Some(held),
                _ => M::get(&out, &name),
            };
            if let Some(was) = was {
                match as_plain {
                    // a word spelled twice is one key twice, quoted
                    // or not
                    None => {
                        *met.twice.borrow_mut() = Some(Twice {
                            key: name,
                            other: None,
                            at: met.at(),
                            values: Some((was.shown(), value.shown())),
                            one_name: None,
                            place: String::new(),
                        });
                        return Err(de::Error::custom("a key written twice"));
                    }
                    // `31` twice, or the text "31" beside the number
                    Some(_) => met.alike.borrow_mut().push(Alike {
                        mapping,
                        at: met.at(),
                        first: name.clone(),
                        second: name.clone(),
                        values: Some((was.shown(), value.shown())),
                    }),
                }
            } else if let Some(as_plain) = as_plain {
                if let Some(first) = plain.get(&as_plain) {
                    met.alike.borrow_mut().push(Alike {
                        mapping,
                        at: met.at(),
                        first: first.clone(),
                        second: name.clone(),
                        values: M::get(&out, first).map(|was| (was.shown(), value.shown())),
                    });
                }
                plain.entry(as_plain).or_insert_with(|| name.clone());
            }
            // The merge key is the plain scalar `<<`; in quotes it is
            // a text, and names a member.
            if written_plain && name == "<<" && value.merges() {
                merge = Some(value);
                continue;
            }
            M::set(&mut out, name, value);
        }
        // What the mapping writes itself wins over what it merges,
        // wherever the merge key stands, and the merged keys follow
        // its own. A source's own merge was applied when the source
        // was read: an alias is read as its anchor was written.
        for source in merge.map(M::sources).unwrap_or_default() {
            for (name, value) in M::entries(source) {
                if M::get(&out, &name).is_none() {
                    M::set(&mut out, name, value);
                }
            }
        }
        Ok(M::mapping(out))
    }
    // A tagged node (`!scroll Theogony`): the models have no tag, so
    // the value under it.
    fn visit_enum<A: EnumAccess<'de>>(self, data: A) -> Result<M, A::Error> {
        let (_tag, value) = data.variant::<String>()?;
        value.newtype_variant_seed(self)
    }
}

/// A mapping's key, read as its mapping's reading reads keys.
#[derive(Clone, Copy)]
struct Key<'m> {
    met: &'m Met<'m>,
    keys: Keys,
    /// The mapping, and the key's ordinal among its keys.
    place: (usize, usize),
}

/// A key as it was read.
enum KeyRead {
    /// The text it is written as, and whether that is a plain
    /// scalar, in no quotes.
    Text { name: String, plain: bool },
    /// The value of its type: a list or a mapping where the key is
    /// one.
    Typed(Yaml),
}

impl Key<'_> {
    /// Whether the key is read as the text it is written as: under
    /// the reading by names, where it is no list and no mapping.
    fn as_text(&self) -> bool {
        self.keys == Keys::AsWritten && !self.met.structures.borrow().contains(&self.place)
    }

    fn string(&self, v: &str, plain: bool) -> KeyRead {
        match self.as_text() {
            true => KeyRead::Text {
                name: v.to_owned(),
                plain,
            },
            false => KeyRead::Typed(Yaml::String(v.to_owned())),
        }
    }
}

impl<'de> DeserializeSeed<'de> for Key<'_> {
    type Value = KeyRead;
    fn deserialize<D: de::Deserializer<'de>>(self, d: D) -> Result<KeyRead, D::Error> {
        match self.as_text() {
            true => d.deserialize_str(self),
            false => d.deserialize_any(self),
        }
    }
}

impl<'de> Visitor<'de> for Key<'_> {
    type Value = KeyRead;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a mapping's key that is a scalar")
    }
    // (lent from the source: a plain scalar of one line, or a quoted
    // one that holds no escape)
    fn visit_borrowed_str<E>(self, v: &'de str) -> Result<KeyRead, E> {
        Ok(self.string(v, self.met.plain_in_source(v)))
    }
    // (a text the parser made: a quoted scalar with an escape, or a
    // block's lines; never a plain `<<`)
    fn visit_str<E>(self, v: &str) -> Result<KeyRead, E> {
        Ok(self.string(v, false))
    }
    fn visit_string<E>(self, v: String) -> Result<KeyRead, E> {
        Ok(self.string(&v, false))
    }
    fn visit_bool<E>(self, v: bool) -> Result<KeyRead, E> {
        Ok(KeyRead::Typed(Yaml::Bool(v)))
    }
    fn visit_i64<E>(self, v: i64) -> Result<KeyRead, E> {
        Ok(KeyRead::Typed(Yaml::Number(v.into())))
    }
    fn visit_u64<E>(self, v: u64) -> Result<KeyRead, E> {
        Ok(KeyRead::Typed(Yaml::Number(v.into())))
    }
    fn visit_f64<E>(self, v: f64) -> Result<KeyRead, E> {
        Ok(KeyRead::Typed(Yaml::Number(v.into())))
    }
    fn visit_unit<E>(self) -> Result<KeyRead, E> {
        Ok(KeyRead::Typed(Yaml::Null))
    }
    // A key that is a list or a mapping: the parser's own value of
    // it, and its place noted for the reading by names.
    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<KeyRead, A::Error> {
        self.met.structures.borrow_mut().insert(self.place);
        Yaml::deserialize(de::value::SeqAccessDeserializer::new(seq)).map(KeyRead::Typed)
    }
    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<KeyRead, A::Error> {
        self.met.structures.borrow_mut().insert(self.place);
        Yaml::deserialize(de::value::MapAccessDeserializer::new(map)).map(KeyRead::Typed)
    }
    fn visit_enum<A: EnumAccess<'de>>(self, data: A) -> Result<KeyRead, A::Error> {
        let (_tag, value) = data.variant::<String>()?;
        value.newtype_variant_seed(self)
    }
}

/// A value of the parser's own model in the JSON data model, a key
/// that is no text spelled by its type (how a refusal shows a value
/// of a header).
fn yaml_to_json(value: Yaml) -> Json {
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

/// A key of the parser's own model as the text JSON keys are: the
/// name of a key that is a list or a mapping.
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
        // a key that is a list is named as YAML writes it, and the
        // keys beside it as they are written
        assert_eq!(
            read("[1, 2]: pair\n0x1F: a\nTrue: b\n"),
            r#"{"- 1\n- 2":"pair","0x1F":"a","True":"b"}"#
        );
    }

    /// A file with a key that is a list or a mapping refuses a key
    /// written twice as any file does, alone and in a stream (the
    /// review of 2026-12-17, values W3: it kept the last of the two).
    #[test]
    fn a_key_that_is_a_structure_does_not_change_the_refusals() {
        let one_name = "TWICE: the keys \"31\" and 31 of the mapping at the root are two \
                        keys in YAML, a text and the number it spells, and one name here: the \
                        file is refused; rename one of the two";
        assert_eq!(read("? [1, 2]\n: pair\n\"31\": a\n31: b\n"), one_name);
        assert_eq!(
            read("a: 1\n---\n? [1, 2]\n: pair\n\"31\": a\n31: b\n"),
            "TWICE: the keys \"31\" and 31 of the mapping at /2 are two keys in YAML, a text \
             and the number it spells, and one name here: the file is refused; rename one of \
             the two"
        );
        assert!(
            read("? {a: 1}\n: pair\nshelf: epic\nshelf: lyric\n")
                .starts_with("TWICE: the key 'shelf' is written twice in the mapping at the root")
        );
        assert!(
            read("[1, 2]: pair\n[1, 2]: again\n")
                .starts_with("TWICE: the key '- 1\n- 2' is written twice")
        );
        // past such a key a text fails in its own words
        assert!(read("[1, 2]: pair\nb: [1\n").starts_with("OTHER: "));
    }

    /// The merge key is the plain scalar `<<`. In quotes it names a
    /// member (values B5: it was merged, the member gone and its
    /// fields its parent's).
    #[test]
    fn a_quoted_merge_key_is_a_text() {
        assert_eq!(
            read(
                "base: &b\n  room: east\nplain:\n  <<: *b\n  title: Iliad\nquoted:\n  \
                 \"<<\": *b\n  title: Odyssey\nsingle:\n  '<<': {room: west}\n  title: \
                 Theogony\n"
            ),
            r#"{"base":{"room":"east"},"plain":{"title":"Iliad","room":"east"},"quoted":{"<<":{"room":"east"},"title":"Odyssey"},"single":{"<<":{"room":"west"},"title":"Theogony"}}"#
        );
        assert_eq!(
            read("ops:\n  \"<<\": {name: shift left}\n  \">>\": {name: shift right}\n"),
            r#"{"ops":{"<<":{"name":"shift left"},">>":{"name":"shift right"}}}"#
        );
        // in a flow mapping, after text that is not ASCII, through
        // an alias, and with an escape
        assert_eq!(
            read("ποιητής: Ὅμηρος\nb: &b {room: east}\nc: {<<: *b, \"<<\": 1}\n"),
            "TWICE: the key '<<' is written twice in the mapping at /c (it begins at line 3 \
             column 4): a YAML mapping's keys are unique"
        );
        assert_eq!(
            read("ποιητής: Ὅμηρος\nb: &b {room: east}\nc: {<<: *b}\nd: {'<<': *b}\n"),
            r#"{"ποιητής":"Ὅμηρος","b":{"room":"east"},"c":{"room":"east"},"d":{"<<":{"room":"east"}}}"#
        );
        assert_eq!(
            read("b: &b {room: east}\nc:\n  \"\\x3c<\": *b\n"),
            r#"{"b":{"room":"east"},"c":{"<<":{"room":"east"}}}"#
        );
        // a `<<` over what is no mapping stays the key it is
        assert_eq!(
            read("b:\n  <<: [1, 2]\n  title: Odyssey\nc:\n  <<: []\n"),
            r#"{"b":{"<<":[1,2],"title":"Odyssey"},"c":{"<<":[]}}"#
        );
    }

    /// A header's reading: the same keys, merge and refusals, and
    /// the values as YAML has them.
    #[test]
    fn single_keeps_what_the_json_model_cannot() {
        let Ok(Yaml::Mapping(map)) = single("0x1F: .inf\nbase: &b {x: 1}\nm:\n  <<: *b\n") else {
            panic!("read");
        };
        let names: Vec<String> = map.keys().cloned().map(yaml_key_to_string).collect();
        assert_eq!(names, ["0x1F", "base", "m"]);
        assert_eq!(map["0x1F"].as_f64(), Some(f64::INFINITY));
        assert_eq!(map["m"]["x"].as_i64(), Some(1));
        assert!(matches!(
            single("tags: epic\ntags: greek\n"),
            Err(Failure::Twice(_))
        ));
        assert_eq!(read("a: .inf\n"), r#"{"a":null}"#);
    }

    /// A document and a stream in the parser's own value: the floats
    /// that are no finite number kept, in a mapping, under a merge
    /// and in each document of a stream, and everything else what
    /// [`document`] reads, its refusals with it.
    #[test]
    fn document_typed_keeps_the_floats_and_reads_as_document_does() {
        let Ok(Yaml::Mapping(map)) =
            document_typed("0x1F: .inf\nbase: &b {x: -.inf}\nm:\n  <<: *b\n")
        else {
            panic!("read");
        };
        assert_eq!(map["0x1F"].as_f64(), Some(f64::INFINITY));
        assert_eq!(map["m"]["x"].as_f64(), Some(f64::NEG_INFINITY));
        let Ok(Yaml::Sequence(documents)) = document_typed("a: .nan\n---\nb: [.inf, 1]\n") else {
            panic!("read");
        };
        assert_eq!(documents.len(), 2);
        assert!(documents[0]["a"].as_f64().is_some_and(f64::is_nan));
        assert_eq!(documents[1]["b"][0].as_f64(), Some(f64::INFINITY));
        // the same value in the JSON data model, and the same refusal
        let typed = |text: &str| match document_typed(text) {
            Ok(value) => yaml_to_json(value).to_string(),
            Err(Failure::Twice(twice)) => format!("TWICE: {twice}"),
            Err(Failure::Other(e)) => format!("OTHER: {e}"),
        };
        for text in [
            "",
            "a: .inf\n",
            "0x1F: a\n\"31\": b\nTrue: [1, 2.5, ~, yes]\n",
            "[1, 2]: pair\n0x1F: a\n",
            "base: &b\n  room: east\nepic:\n  <<: *b\n  title: Iliad\n",
            "scroll: !scroll Theogony\nn: 18446744073709551615\n",
            "a: 1\n---\nb: 2\n",
            "---\na: 1\n",
            "shelf: epic\nshelf: lyric\n",
            "a: 1\n---\nshelves:\n  - room: east\n    room: west\n",
            "\"31\": a\n31: b\n",
            "0x1F: a\n31: b\n",
            "a: [1\n",
            "a: 1\n---\nb: [1, 2\n",
        ] {
            assert_eq!(typed(text), read(text), "{text:?}");
        }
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
