//! YAML adapter for Quarb. YAML is the JSON data model with a
//! different surface syntax, so a document parses to a
//! [`quarb_json::JsonAdapter`] — every JSON recipe applies to a
//! `.yaml`/`.yml` file unchanged.
//!
//! One answer is YAML's own: `:::type` names a container by YAML's
//! word for it, `mapping` or `sequence`, where a JSON file answers
//! `object` or `array`.
//!
//! YAML admits one shape JSON does not: mappings whose keys are not
//! strings (numbers, booleans, `null`). Those keys are stringified on
//! the way in, since JSON object keys are always strings, so such a
//! document is still queryable rather than rejected.
//!
//! A file may hold several documents, `---` between them (a
//! Kubernetes manifest does). A file of two or more mounts with the
//! root a list of the documents in file order, as a JSON lines file's
//! root is the list of its lines: `/*[::kind = "Deployment"]` reads
//! one kind, `^ | :::length` counts them. A file of one document is
//! that document, a leading `---` or not, so a document does not
//! change shape for having a separator before it.
//!
//! A float that is no finite number, `.inf` and `.nan` in the
//! spellings YAML has for them, is that float (`inf`, `-inf`, `nan`),
//! as the CBOR adapter reads one. JSON has no number for it, and it
//! was read as null (the user's ruling AS238 of 2026-12-10).

use quarb_json::{JsonAdapter, Kept, Reading};
use serde_json::Value as Json;
use serde_yaml_ng::Value as Yaml;

/// Parse YAML `text` into a JSON-model adapter.
pub fn parse(text: &str) -> Result<JsonAdapter, serde_yaml_ng::Error> {
    parse_as(text, Reading::Node)
}

/// Parse YAML `text` under the given reading (the property reading
/// is `yaml2:FILE`).
pub fn parse_as(text: &str, reading: Reading) -> Result<JsonAdapter, serde_yaml_ng::Error> {
    // The one reader (`quarb::yaml`): a key named by the text it is
    // written as, a tag of the file's own dropped, a merge key
    // applied, a stream of documents the list of them, and a key
    // written twice in one mapping the file's refusal (the user's
    // rulings AS237 and AS245 of 2026-12-10).
    //
    // A float that is no finite number, `.inf` and `.nan`, is that
    // float, as CBOR reads one (his ruling AS238 of that day). It
    // was null: the JSON value the reader hands over has no number
    // for it. The reader has it in the parser's own value, so a text
    // that may hold one is read into that and brought to the JSON
    // value here, the float kept beside it for the adapter
    // (`quarb_json::Kept`). Any other text is read as it was.
    let mut kept = Kept::new();
    let value = match may_hold_such_a_float(text) {
        true => quarb::yaml::document_typed(text).map(|document| json_of(document, &mut kept)),
        false => quarb::yaml::document(text),
    };
    value
        .map(|value| JsonAdapter::from_json_value_as(value, reading).restore(kept))
        // YAML's own words for its containers, as `:::type` answers
        // them (the user's ruling of 2026-12-22, "the table as
        // given"): they were JSON's, `object` and `array`.
        .map(|adapter| adapter.with_container_types("mapping", "sequence"))
        .map_err(quarb::yaml::Failure::into_error)
}

/// Whether `text` may hold a float that is no finite number. YAML
/// spells one `.inf`, `.Inf`, `.INF`, `.nan`, `.NaN` or `.NAN`, an
/// infinity under a sign as well, and the parser reads one in two
/// places: a plain scalar, which stands in the text as it is
/// spelled, and a scalar under the tag `!!float` in any style, a
/// quoted one with its escapes undone (`!!float "\x2einf"`), so a
/// text with a tag may hold one that it spells nowhere. A text with
/// no such spelling and no `!` holds none.
fn may_hold_such_a_float(text: &str) -> bool {
    text.contains('!')
        || text.as_bytes().windows(4).any(|w| {
            w[0] == b'.'
                && (w[1..].eq_ignore_ascii_case(b"inf") || w[1..].eq_ignore_ascii_case(b"nan"))
        })
}

/// A document of the parser's own value in the JSON data model, as
/// the reader gives it there, with the floats the model cannot write
/// kept beside it ([`Kept`]). The keys are texts already, the
/// reader's.
fn json_of(value: Yaml, kept: &mut Kept) -> Json {
    match value {
        Yaml::Null => Json::Null,
        Yaml::Bool(truth) => Json::Bool(truth),
        // signed, else unsigned, else a float, as the reader has a
        // number
        Yaml::Number(number) => match (number.as_i64(), number.as_u64(), number.as_f64()) {
            (Some(whole), _, _) => Json::Number(whole.into()),
            (_, Some(natural), _) => Json::Number(natural.into()),
            (_, _, Some(float)) => kept.float(float),
            _ => Json::Null,
        },
        Yaml::String(text) => kept.text(text),
        Yaml::Sequence(items) => Json::Array(items.into_iter().map(|v| json_of(v, kept)).collect()),
        Yaml::Mapping(map) => Json::Object(
            map.into_iter()
                .map(|(key, v)| (quarb::yaml::yaml_key_to_string(key), json_of(v, kept)))
                .collect(),
        ),
        Yaml::Tagged(tagged) => json_of(tagged.value, kept),
    }
}

/// A YAML header at the top of a text (a Markdown note's front
/// matter): its keys in order, each value in Quarb's data model, and
/// the text after it.
///
/// A header counts only when the first line is `---`, a later line
/// is `---` or `...`, and what stands between parses as a YAML
/// mapping. Anything else (a rule that opens a document, a block
/// that is a list or a sentence, a header never closed) is no
/// header, and the text is the caller's as it stands.
///
/// Values keep their YAML types: a number is a number, a list a
/// list, a nested mapping a record with its keys in order. A date is
/// the text the author wrote; reading it as an instant is the
/// caller's (a curated `published`).
///
/// The block is read by the one reader of YAML, as a file is
/// (`quarb::yaml::single`): a key is named by the text it is
/// written as, a merge key is applied, and a key written twice
/// makes the block no header. (It was read by the parser's own
/// value, which named a key by its type, `0x1F` as `31`, kept a
/// merge key as a key `<<`, and took the text `"31"` beside the
/// number `31` as two fields of one name: the review of 2026-12-17,
/// adapters W1.)
pub fn front_matter(text: &str) -> Option<(Vec<(String, quarb::Value)>, &str)> {
    let t = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = t.split_inclusive('\n');
    if lines.next()?.trim_end() != "---" {
        return None;
    }
    let mut at = t.find('\n')? + 1;
    let open = at;
    for line in lines {
        let l = line.trim_end();
        if l == "---" || l == "..." {
            let block = &t[open..at];
            let body = &t[at + line.len()..];
            // a header with nothing in it is a header still (the
            // two lines a static site marks a page with): it
            // declares nothing, and is no part of the text
            if block.trim().is_empty() {
                return Some((Vec::new(), body));
            }
            let map = match quarb::yaml::single(block) {
                Ok(serde_yaml_ng::Value::Mapping(map)) => map,
                Ok(_) => return None,
                Err(failure) => {
                    header_unread(failure);
                    return None;
                }
            };
            let entries = map
                .into_iter()
                .map(|(k, v)| (quarb::yaml::yaml_key_to_string(k), yaml_to_value(v)))
                .collect();
            return Some((entries, body));
        }
        at += line.len();
    }
    None
}

/// A YAML value in Quarb's data model.
fn yaml_to_value(value: serde_yaml_ng::Value) -> quarb::Value {
    use quarb::Value;
    use serde_yaml_ng::Value as Yaml;
    match value {
        Yaml::Null => Value::Null,
        Yaml::Bool(b) => Value::Bool(b),
        Yaml::Number(n) => match n.as_i64() {
            Some(i) => Value::Int(i),
            None => n.as_f64().map_or(Value::Null, Value::Float),
        },
        Yaml::String(s) => Value::Str(s),
        Yaml::Sequence(items) => Value::list(items.into_iter().map(yaml_to_value).collect()),
        Yaml::Mapping(map) => Value::record(
            map.into_iter()
                .map(|(k, v)| (quarb::yaml::yaml_key_to_string(k), yaml_to_value(v)))
                .collect(),
        ),
        Yaml::Tagged(tagged) => yaml_to_value(tagged.value),
    }
}

/// YAML_HEADER_UNREAD (the user's ruling AS246 of 2026-12-10, as
/// lang read it): a block between the two lines that writes a key
/// twice is no YAML and so no header, and that is told at the mount,
/// the key named and its two values shown, each shortened, so that a
/// search finds the note among many (the readers that take a header
/// are handed the text alone and cannot name the file). The text was
/// read as one with no header in silence, its declared title, its
/// author and its tags gone with it.
fn header_unread(failure: quarb::yaml::Failure) {
    let quarb::yaml::Failure::Twice(twice) = failure else {
        return;
    };
    // (a text shortened inside its quotes, anything else as JSON
    // writes it)
    let cut = |text: &str, to: usize| match text.chars().count() > to {
        true => format!("{}…", text.chars().take(to - 1).collect::<String>()),
        false => text.to_string(),
    };
    let short = |v: &serde_json::Value| match v {
        serde_json::Value::String(text) => format!("\"{}\"", cut(text, 38)),
        other => cut(&other.to_string(), 40),
    };
    let keys = match &twice.other {
        Some(other) => format!("its keys '{}' and '{other}' are one key", twice.key),
        None => format!("its key '{}' is", twice.key),
    };
    let values = match &twice.values {
        Some((first, second)) => format!(" ({}, {})", short(first), short(second)),
        None => String::new(),
    };
    let why = match twice.one_name {
        Some(plain) => format!(
            "its keys \"{0}\" and {0} are two keys in YAML, a text and {plain}, and one \
             name here{values}",
            twice.key
        ),
        None => format!("{keys} written twice{values}, and a YAML mapping's keys are unique"),
    };
    quarb::raise_at_mount(quarb::Diagnostic::warning(
        quarb::diagnostic::YAML_HEADER_UNREAD,
        "mount",
        format!("the YAML header is not read: {why}; the text is read with no header"),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A text that may hold such a float is read into the parser's
    /// own value and brought to the JSON value here; any other is
    /// read into the JSON value by the reader. The two are one
    /// value, whichever way a text goes: its keys, its numbers, a
    /// merge, a stream.
    #[test]
    fn the_two_ways_to_the_json_value_agree() {
        for text in [
            "",
            "title: Iliad\nbooks: 24\nscore: 4.5\ndraft: false\nnote: ~\n",
            "0x1F: a\n\"31\": b\nTrue: [1, -2, 2.50, 1e3, 0o17, ~, yes]\n",
            "n: 18446744073709551615\nm: -9223372036854775808\nz: -0.0\n",
            "[1, 2]: pair\n0x1F: a\n",
            "base: &b\n  room: east\nepic:\n  <<: *b\n  title: Iliad\n",
            "scroll: !scroll Theogony\nwhy: read it!\n",
            "a: 1\n---\nb: 2\n---\n- [x, {y: 1}]\n",
        ] {
            let read = quarb::yaml::document(text).unwrap();
            let mut kept = Kept::new();
            let brought = json_of(quarb::yaml::document_typed(text).unwrap(), &mut kept);
            assert_eq!(brought, read, "{text:?}");
        }
    }

    /// Every spelling of such a float is seen, in any place of a
    /// text, and so is a tag, under which one may be spelled in
    /// escapes. Words that are no such spelling are not.
    #[test]
    fn a_text_that_may_hold_such_a_float_is_told() {
        for text in [
            ".inf",
            "a: .Inf\n",
            "- -.INF\n",
            "a: [1, +.inf]\n",
            "a: .nan\n",
            "a: .NaN\n",
            "a: .NAN\n",
            "a: !!float \"\\x2einf\"\n",
        ] {
            assert!(may_hold_such_a_float(text), "{text:?}");
        }
        for text in [
            "",
            "a: 1.5\n",
            "a: inf\nb: nan\nc: Infinity\n",
            "info: none\nnano: tube\nsize: 1.5\n",
        ] {
            assert!(!may_hold_such_a_float(text), "{text:?}");
        }
    }
}
