//! The protocol-agnostic core: one set of operations, two codecs.
//!
//! Both transports (LSP JSON-RPC over stdio, kaivrpc over a Unix
//! socket) decode into these calls and encode the same answers.
//! The engine is the single source of truth: diagnostics come
//! from the real parser (what refuses here refuses in `qua`),
//! completions from `quarb::complete` — the same registry the
//! highlighter and quai read.
//!
//! Positions: a parse error carries the character offset where
//! the parser stopped (`QuarbError::offset`), which anchors the
//! range — through the backticked token when the message names
//! one, else one character. An error with no offset falls back
//! to the first occurrence of its backticked token in the text,
//! and when nothing anchors, the whole first line is the range.

use serde::Serialize;

/// One diagnostic, zero-based positions, single line.
#[derive(Debug, Clone, Serialize)]
pub struct Diag {
    pub line: u32,
    pub col_start: u32,
    pub col_end: u32,
    pub message: String,
}

/// One completion candidate with its kind, as the wire sees it.
#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub label: String,
    /// "command" | "accessor" | "child" | "property" | "trait": the
    /// word an editor shows beside the label (ruling 2026-11-10: what
    /// stands after a pipe is a command, whichever pipe; a thread
    /// accessor is an accessor)
    pub kind: &'static str,
}

/// A model file opens with a statement of a model. The list of
/// statements is the model parser's own (`quarb_model::STATEMENTS`),
/// less `def` and `macro`, which every host reads as definitions or
/// as a query: the rule a session's cell is read by. (Five words
/// were listed here by hand, so a model file that opened with
/// `trait`, `alias` or `unit` was given a query's diagnostics.)
/// Diagnostics cover query files only: the model grammar has its
/// own statement-level errors, which the engine reports per
/// statement.
fn is_defs(text: &str) -> bool {
    text.lines()
        .map(str::trim_start)
        .find(|l| !l.is_empty() && !l.starts_with('#'))
        .and_then(|l| l.split_whitespace().next())
        .is_some_and(|first| {
            quarb_model::STATEMENTS.contains(&first) && !matches!(first, "def" | "macro")
        })
}

/// Parse `text` as a query; on refusal, one anchored diagnostic.
pub fn diagnostics(text: &str) -> Vec<Diag> {
    let query = text.trim_end();
    if query.is_empty() || is_defs(query) {
        return Vec::new();
    }
    match quarb::reflect::QueryArbor::parse(query) {
        Ok(_) => Vec::new(),
        Err(e) => {
            let message = e.to_string();
            let (line, col_start, col_end) = match e.offset() {
                Some(at) => anchor_at(query, at, &message),
                None => anchor(query, &message),
            };
            vec![Diag {
                line,
                col_start,
                col_end,
                message,
            }]
        }
    }
}

/// The range at a character offset: the backticked token's length
/// when the text there starts with it, else one character.
fn anchor_at(text: &str, at: usize, message: &str) -> (u32, u32, u32) {
    let byte = text.char_indices().nth(at).map_or(text.len(), |(b, _)| b);
    let (line, col) = line_col(text, byte);
    let len = backticked(message)
        .filter(|tok| text[byte..].starts_with(tok))
        .map_or(1, |tok| tok.chars().count() as u32);
    (line, col, col + len)
}

/// Locate the error's backticked token in the text, if any.
fn anchor(text: &str, message: &str) -> (u32, u32, u32) {
    if let Some(tok) = backticked(message) {
        if let Some(byte) = text.find(tok) {
            let (line, col) = line_col(text, byte);
            return (line, col, col + tok.chars().count() as u32);
        }
    }
    let first_len = text.lines().next().unwrap_or("").chars().count() as u32;
    (0, 0, first_len.max(1))
}

fn backticked(message: &str) -> Option<&str> {
    let start = message.find('`')? + 1;
    let end = start + message[start..].find('`')?;
    let tok = &message[start..end];
    (!tok.is_empty()).then_some(tok)
}

fn line_col(text: &str, byte: usize) -> (u32, u32) {
    let head = &text[..byte];
    let line = head.matches('\n').count() as u32;
    let col = head.rsplit('\n').next().unwrap_or("").chars().count() as u32;
    (line, col)
}

/// Completion at a zero-based line/character position.
pub fn completions(text: &str, line: u32, character: u32) -> Vec<Item> {
    let cursor = byte_at(text, line, character);
    quarb::complete::complete(text, cursor)
        .into_iter()
        .map(|c| Item {
            label: c.text,
            kind: match c.kind {
                quarb::complete::Kind::Command | quarb::complete::Kind::ContextCommand => "command",
                quarb::complete::Kind::Accessor => "accessor",
                quarb::complete::Kind::Child => "child",
                quarb::complete::Kind::Property => "property",
                quarb::complete::Kind::Trait => "trait",
            },
        })
        .collect()
}

fn byte_at(text: &str, line: u32, character: u32) -> usize {
    let mut offset = 0;
    for (i, l) in text.split_inclusive('\n').enumerate() {
        if i as u32 == line {
            let col: usize = l.chars().take(character as usize).map(char::len_utf8).sum();
            return offset + col.min(l.len());
        }
        offset += l.len();
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_query_is_clean() {
        assert!(diagnostics("/books/*[::price > 20]::title").is_empty());
    }

    #[test]
    fn refusal_is_anchored() {
        // The bare : needs a key; the diagnostic lands on it.
        let d = diagnostics("/tags/* | %(:)");
        assert_eq!(d.len(), 1, "{d:?}");
        assert!(d[0].message.contains(":"), "{}", d[0].message);
    }

    #[test]
    fn defs_files_pass_through() {
        assert!(diagnostics("node /people/person: /teams/*;").is_empty());
    }

    /// A model file is left alone whichever statement opens it: the
    /// model parser's list says what a statement is.
    #[test]
    fn a_model_file_is_left_alone_whatever_statement_opens_it() {
        for text in [
            "trait <late>: [::year > 1700];",
            "alias b: /books/*;",
            "unit parasang = 5.5 km;",
            "units si;",
            "\n  mount s=shelf.json;\nnode /x: /y;",
            "weight-potential x: 1;",
            "property ::year: int;",
        ] {
            assert!(diagnostics(text).is_empty(), "{text}");
        }
        // a path whose first name begins as a statement's word does is
        // a query, and is diagnosed as one
        assert_eq!(diagnostics("/nodes/* | %(:)").len(), 1);
        assert_eq!(diagnostics("//trait | %(:)").len(), 1);
    }

    /// Ruling 2026-11-10: what stands after a pipe is a command,
    /// whichever pipe, and a thread accessor is an accessor; no item
    /// says "function", "aggregate" or "register".
    #[test]
    fn completions_are_labelled_by_the_ruled_words() {
        let kind_of = |text: &str, label: &str| {
            completions(text, 0, text.len() as u32)
                .into_iter()
                .find(|i| i.label == label)
                .map(|i| i.kind)
        };
        assert_eq!(kind_of("/a | up", "upper"), Some("command"));
        assert_eq!(kind_of("/a @| co", "count"), Some("command"));
        let all: Vec<&str> = ["/a | ", "/a @| ", "/a | $"]
            .iter()
            .flat_map(|t| completions(t, 0, t.len() as u32))
            .map(|i| i.kind)
            .collect();
        assert!(all.contains(&"accessor"), "{all:?}");
        assert!(
            all.iter()
                .all(|k| !matches!(*k, "function" | "aggregate" | "register")),
            "{all:?}"
        );
    }

    #[test]
    fn completion_positions_are_utf16_agnostic_enough() {
        let items = completions("/cf/entry @| co", 0, 15);
        assert!(items.iter().any(|i| i.label == "count"));
    }
}
