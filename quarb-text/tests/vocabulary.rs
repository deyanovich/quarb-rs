//! The text level's vocabulary, held to the reads.
//!
//! `VOCABULARY` lists the property names the level answers whatever
//! the document; a name of it is never told of as unknown (ruling
//! 2026-11-25). The list is what the three reads match on by name
//! and the keys the readings file a node's fields under themselves,
//! so it is held to both here: a name added to a read and not to the
//! list would be told of on a node that lacks it, and a name in the
//! list nothing answers would hide a mistyped one.

use regex::Regex;
use std::collections::BTreeSet;

/// The body of `fn NAME(` in `source`, up to the next `fn` at the
/// same or a shallower indent.
fn body<'a>(source: &'a str, head: &str) -> &'a str {
    let at = source.find(head).unwrap_or_else(|| panic!("no {head}"));
    let indent = source[..at].rsplit('\n').next().unwrap().len();
    let rest = &source[at + head.len()..];
    let end = rest
        .match_indices("\n")
        .find(|(i, _)| {
            let line = &rest[i + 1..];
            let lead = line.len() - line.trim_start_matches(' ').len();
            let line = line.trim_start_matches(' ');
            lead <= indent
                && (line.starts_with("fn ")
                    || line.starts_with("pub fn ")
                    || line.starts_with("pub(super) fn ")
                    || line.starts_with("///"))
        })
        .map(|(i, _)| i)
        .unwrap_or(rest.len());
    &rest[..end]
}

/// The names a read matches on: the string patterns of its arms
/// (`"a" | "b" =>`, `"a" if … =>`) and the names it compares with
/// (`name == "a"`).
fn names(body: &str, into: &mut BTreeSet<String>) {
    let flat = body.split_whitespace().collect::<Vec<_>>().join(" ");
    let arm = Regex::new(r#"((?:"[A-Za-z_-]+" \| )*"[A-Za-z_-]+") (?:if [^{};]*?)?=>"#).unwrap();
    let word = Regex::new(r#""([A-Za-z_-]+)""#).unwrap();
    for m in arm.captures_iter(&flat) {
        for w in word.captures_iter(&m[1]) {
            into.insert(w[1].to_string());
        }
    }
    let compared = Regex::new(r#"name == "([A-Za-z_-]+)""#).unwrap();
    for m in compared.captures_iter(&flat) {
        into.insert(m[1].to_string());
    }
}

#[test]
fn the_vocabulary_is_what_the_reads_match_on() {
    let lib = include_str!("../src/lib.rs");
    let tier = include_str!("../src/tier.rs");
    let ann = include_str!("../src/ann.rs");
    let mut read = BTreeSet::new();
    names(
        body(
            lib,
            "fn property(&self, node: NodeId, name: &str) -> Option<Value> {",
        ),
        &mut read,
    );
    names(
        body(
            tier,
            "fn v_property(&self, v: Virt, name: &str) -> Option<Value> {",
        ),
        &mut read,
    );
    names(
        body(
            ann,
            "fn a_property(&self, row: u32, name: &str) -> Option<Value> {",
        ),
        &mut read,
    );
    // the annotations that answer at `::`
    let aliased = body(
        lib,
        "fn aliased_metadata(&self, _node: NodeId) -> &'static [&'static str] {",
    );
    for w in Regex::new(r#""([a-z]+)""#).unwrap().captures_iter(aliased) {
        read.insert(w[1].to_string());
    }
    // the keys the readings file a node's fields under themselves
    // (`n.fields = vec![("scheme".to_string(), …)]`,
    // `.fields.push(("prosopon".to_string(), …))`, a cast row's
    // `keys.push(("sem".to_string(), …))`), and the koine route's
    // `kind`, which that crate's own tests hold to this list
    let filed = Regex::new(r#"\("([a-z_]+)"\.to_string\(\),"#).unwrap();
    for source in [lib, ann] {
        for statement in source.split(';') {
            let flat = statement.split_whitespace().collect::<String>();
            if flat.contains(".fields=vec![(")
                || flat.contains(".fields.push((")
                || flat.contains("keys.push((")
            {
                for m in filed.captures_iter(statement) {
                    read.insert(m[1].to_string());
                }
            }
        }
    }
    read.insert("kind".to_string());
    let listed: BTreeSet<String> = quarb_text::VOCABULARY
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(
        listed.len(),
        quarb_text::VOCABULARY.len(),
        "a name is listed twice"
    );
    let unlisted: Vec<_> = read.difference(&listed).collect();
    let unread: Vec<_> = listed.difference(&read).collect();
    assert!(
        unlisted.is_empty(),
        "matched by a read, not in VOCABULARY: {unlisted:?}"
    );
    assert!(
        unread.is_empty(),
        "in VOCABULARY, matched by no read: {unread:?}"
    );
}

/// The names a node's record lists as the node's own
/// (`OWN_PROPERTIES`) are of the vocabulary, each once.
#[test]
fn a_nodes_own_properties_are_of_the_vocabulary() {
    let mut seen = BTreeSet::new();
    for name in quarb_text::OWN_PROPERTIES {
        assert!(
            quarb_text::VOCABULARY.contains(name),
            "{name} is listed as a node's own and is not in VOCABULARY"
        );
        assert!(seen.insert(*name), "{name} is listed twice");
    }
}
