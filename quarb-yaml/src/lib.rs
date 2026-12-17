//! YAML adapter for Quarb. YAML is the JSON data model with a
//! different surface syntax, so a document parses to a
//! [`quarb_json::JsonAdapter`] — every JSON recipe applies to a
//! `.yaml`/`.yml` file unchanged.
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

use quarb_json::{JsonAdapter, Reading};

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
    quarb::yaml::document(text)
        .map(|value| JsonAdapter::from_json_value_as(value, reading))
        .map_err(quarb::yaml::Failure::into_error)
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
            let map = match serde_yaml_ng::from_str::<serde_yaml_ng::Value>(block) {
                Ok(serde_yaml_ng::Value::Mapping(map)) => map,
                Ok(_) => return None,
                Err(_) => {
                    header_unread(block);
                    return None;
                }
            };
            let entries = map
                .into_iter()
                .map(|(k, v)| (yaml_key_to_string(k), yaml_to_value(v)))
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
                .map(|(k, v)| (yaml_key_to_string(k), yaml_to_value(v)))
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
fn header_unread(block: &str) {
    let Err(quarb::yaml::Failure::Twice(twice)) = quarb::yaml::document(block) else {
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

/// Render a YAML mapping key as the string JSON uses for its object
/// keys.
fn yaml_key_to_string(key: serde_yaml_ng::Value) -> String {
    use serde_yaml_ng::Value as Yaml;
    match key {
        Yaml::String(s) => s,
        Yaml::Bool(b) => b.to_string(),
        Yaml::Number(n) => n.to_string(),
        Yaml::Null => "null".to_string(),
        // Collection keys are rare; render them the way YAML would.
        other => serde_yaml_ng::to_string(&other)
            .map(|s| s.trim_end().to_string())
            .unwrap_or_default(),
    }
}
