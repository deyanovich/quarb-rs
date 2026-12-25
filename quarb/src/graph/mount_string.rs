//! The mount string: what is written for one source,
//! `[NAME=][READING:]TARGET[?OPTIONS]` (the user's term and rulings
//! of 2026-12-01, "analogous to SQL connection strings").
//!
//! It is read by its text alone, the same on every host: the command
//! line, a session's line, a model's statement, a browser that has
//! no disk. (Two readers stood before this one. Each looked at the
//! disk to tell a name from a path and a path from its options, one
//! of them only half the time, so the same text read one way in
//! `qua` and another in `quai`, and a third way with options on.)
//!
//! - `NAME=` in front, where NAME is a name a bare path step spells
//!   ([`crate::bare_step_spells`]): the source's name. The first `=`
//!   alone is asked.
//! - `WORD://…`: a URL, taken whole, whatever the scheme.
//! - `WORD:` not followed by `//`: a reading (`text:`, `json2:`) or a
//!   source's own scheme (`kafka:`), and the word must be one the
//!   host knows. An unknown word is refused and never read as a
//!   file's name, so a reading a later release adds cannot change
//!   what an older line means. One letter before `:\` or `:/` is a
//!   drive. A format is no such word on any host (the user's ruling
//!   of 2026-12-02): it is an option of the target, `?format=csv`,
//!   and `csv:` is refused with the string that replaces it.
//! - the first `?` outside quotes opens the options.
//! - a target in double quotes is taken whole: nothing in it is read
//!   as a name, a reading or options, a `?` among them (the user's
//!   ruling of 2026-12-01: "quotes take the target whole" with no
//!   exception); a quote inside is `\"`.

use crate::QuarbError;
use crate::graph::source::READINGS;
use crate::target::Target;

/// One mount string, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountString {
    /// The name written in front (`lib=`), where one is.
    pub name: Option<String>,
    /// The readings, the target and its options as an opener takes
    /// them, in one text: `json2:shelf.json?root=/books`. A quoted
    /// target stands here without its quotes, with `./` in front
    /// where its own text would read as a name or a word and a colon
    /// (`./year=2024/fleet.json`), so that this text reads back as
    /// itself. It prints masked ([`Target`]); an opener asks for
    /// `target.raw()`.
    pub target: Target,
}

impl MountString {
    /// The mount string as one text that reads back as this one:
    /// `NAME=TARGET`, or the target alone, AS WRITTEN, a password
    /// with it. For a host that reads the string again or keys a
    /// session by it, never for a text a person reads: that is the
    /// string printed (`{}`), which is masked.
    pub fn raw_text(&self) -> String {
        match &self.name {
            Some(name) => format!("{name}={}", self.target.raw()),
            None => self.target.raw().to_string(),
        }
    }
}

/// The mount string as a text may quote it: `NAME=TARGET`, or the
/// target alone, what is secret in the target masked.
impl std::fmt::Display for MountString {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.name {
            Some(name) => write!(f, "{name}={}", self.target),
            None => write!(f, "{}", self.target),
        }
    }
}

/// The word a host's opener takes before a colon, where the target
/// opens with one: letters, then letters, digits, `+`, `.`, `-` (a
/// scheme's own spelling). `None` where the text opens with no such
/// word and colon: a path.
fn head_word(text: &str) -> Option<(&str, &str)> {
    let (word, rest) = text.split_once(':')?;
    let mut chars = word.chars();
    let lettered = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'));
    lettered.then_some((word, rest))
}

/// The notation a format word names, where `word` is one and the
/// `?format=` option of every host takes it: what a browser's session
/// took before a colon through 0.75 (`csv:https://…/data`) and no
/// other host did. A format is said after the target, as an option
/// (the user's ruling of 2026-12-02, "AS9: yes"), under the
/// notation's one name.
pub fn format_word(word: &str) -> Option<&'static str> {
    Some(match word {
        "json" => "json",
        "jsonl" | "ndjson" => "jsonl",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "csv" => "csv",
        "tsv" => "tsv",
        "xml" => "xml",
        "html" => "html",
        "markdown" | "md" => "markdown",
        _ => return None,
    })
}

/// `target` with `option` added to its options: after a `?` of its
/// own where it has none, among them where it has some. A URL's
/// options open at its last `?` (ruling 2026-11-14), a path's at the
/// first one outside quotes.
fn with_option(target: &str, option: &str) -> String {
    let options = if target.contains("://") {
        target.rsplit_once('?').map(|(_, options)| options)
    } else {
        target_and_options(target).1
    };
    match options {
        None => format!("{target}?{option}"),
        Some("") => format!("{target}{option}"),
        Some(_) => format!("{target}&{option}"),
    }
}

/// Whether a target written with no quotes would be read as more
/// than a path: a name in front, or a word and a colon.
fn reads_as_more(target: &str) -> bool {
    let named = target
        .split_once('=')
        .is_some_and(|(left, right)| !right.is_empty() && crate::bare_step_spells(left));
    named || head_word(target).is_some()
}

/// Read one mount string. `knows` says whether the host's openers
/// take a word before a colon beyond the readings (`kafka`, `k8s`,
/// `git`): a word neither a reading nor known is the refusal.
pub fn read_mount_string(
    text: &str,
    knows: &dyn Fn(&str) -> bool,
) -> Result<MountString, QuarbError> {
    read_mount_string_with(text, knows, &format_word)
}

/// [`read_mount_string`] on a host whose `?format=` option takes
/// notations beyond those of every host: `formats` answers the
/// notation a word names, for the refusal that says where a format
/// is written.
pub fn read_mount_string_with(
    text: &str,
    knows: &dyn Fn(&str) -> bool,
    formats: &dyn Fn(&str) -> Option<&'static str>,
) -> Result<MountString, QuarbError> {
    let written = text;
    // (under SYNTAX until the inventory has a word for a mount
    // string that does not read)
    let refused = |why: String| {
        // (the reason may write the target again, as the line to
        // write in its place. The error masks its words whole where
        // it is made. Word by word, a password in quotes that holds
        // spaces was cut at its first space and its tail printed.)
        QuarbError::parse(format!(
            "the mount string '{}': {why}",
            crate::target::redact(written)
        ))
        .with_site("mount")
    };
    if text.trim().is_empty() {
        return Err(refused("names no source".to_string()));
    }
    // the name: the first `=` alone is asked, and what stands before
    // it is a name or the string has none
    let (name, mut rest) = match text.split_once('=') {
        Some((left, right)) if !right.is_empty() && crate::bare_step_spells(left) => {
            (Some(left.to_string()), right)
        }
        _ => (None, text),
    };
    // the readings and the source's own scheme
    let mut target = String::new();
    loop {
        if rest.starts_with('"') {
            break;
        }
        let Some((word, after)) = head_word(rest) else {
            break;
        };
        if after.starts_with("//") {
            // a URL, whole: its `?` is its own
            target.push_str(rest);
            return Ok(MountString {
                name,
                target: Target::new(target),
            });
        }
        if word.len() == 1 && (after.starts_with('\\') || after.starts_with('/')) {
            // a drive
            break;
        }
        if READINGS.contains(&word) {
            target.push_str(word);
            target.push(':');
            rest = after;
            continue;
        }
        if knows(word) {
            // a source's own scheme (`kafka:topic`): whole
            target.push_str(rest);
            return Ok(MountString {
                name,
                target: Target::new(target),
            });
        }
        if let Some(notation) = formats(word) {
            let named = name.as_deref().map(|n| format!("{n}=")).unwrap_or_default();
            return Err(refused(format!(
                "'{word}:' is no reading: a format is an option of the target, written after \
                 it, '{named}{target}{}'",
                with_option(after, &format!("format={notation}"))
            )));
        }
        return Err(refused(format!(
            "'{word}:' is no reading and no source this build opens (the readings: {}); a \
             file whose name opens so is written with './' in front, './{rest}'",
            READINGS.join(", ")
        )));
    }
    // the target, bare or in quotes, and the options after it
    if let Some(quoted) = rest.strip_prefix('"') {
        let mut inner = String::new();
        let mut chars = quoted.char_indices();
        let mut end = None;
        while let Some((at, c)) = chars.next() {
            match c {
                '\\' => match chars.next() {
                    Some((_, e @ ('"' | '\\'))) => inner.push(e),
                    Some((_, e)) => {
                        inner.push('\\');
                        inner.push(e);
                    }
                    None => inner.push('\\'),
                },
                '"' => {
                    end = Some(at + 1);
                    break;
                }
                c => inner.push(c),
            }
        }
        let Some(end) = end else {
            return Err(refused(
                "the quote that opens the target never closes".to_string(),
            ));
        };
        let after = &quoted[end..];
        if !after.is_empty() && !after.starts_with('?') {
            return Err(refused(format!(
                "after the target's closing quote stands '{after}': only the options follow \
                 it, '?name=value'"
            )));
        }
        if inner.is_empty() {
            return Err(refused("the quotes hold no target".to_string()));
        }
        if inner.contains(['?', '"']) {
            // a `?` of the path's own (or a quote): the target is
            // handed on in its quotes, which every reader of a
            // target's options passes over ([`target_and_options`])
            // and every opener takes off ([`unquoted_target`])
            target.push_str(&requoted_target(&inner));
        } else {
            // what the quotes kept from being read is kept from
            // being read again
            let relative =
                !(inner.starts_with('/') || inner.starts_with("./") || inner.starts_with("../"));
            if relative && reads_as_more(&inner) {
                target.push_str("./");
            }
            target.push_str(&inner);
        }
        target.push_str(after);
    } else {
        if rest.is_empty() {
            return Err(refused("names no target".to_string()));
        }
        if rest.contains('"') {
            let (path, _) = target_and_options(rest);
            if path.contains('"') {
                return Err(refused(
                    "a quote stands inside the target: quotes go around the whole target, \
                     '\"…\"', after its name and its readings"
                        .to_string(),
                ));
            }
        }
        target.push_str(rest);
    }
    Ok(MountString {
        name,
        target: Target::new(target),
    })
}

/// A target's path and its options: the options open at the first
/// `?` outside double quotes (`None` where the target has none). A
/// `?` inside quotes is the path's own, and the path comes back in
/// its quotes ([`unquoted_target`] takes them off). A URL's query is
/// its own and is told apart by its host (`split_database_url`).
pub fn target_and_options(target: &str) -> (&str, Option<&str>) {
    let mut quoted = false;
    let mut escaped = false;
    for (at, c) in target.char_indices() {
        if quoted {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                quoted = false;
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            '?' => return (&target[..at], Some(&target[at + 1..])),
            _ => {}
        }
    }
    (target, None)
}

/// What a mount's target names as the source of its nodes (spec:
/// Data Provenance, `:source` is "the document, file, store or page
/// that holds the node"): the file or the store, and nothing of how
/// it is read.
///
/// - A file's path, with the readings written in front of it and
///   the options written after it set aside:
///   `text:notes.md?references=cmos` is the file `notes.md`.
/// - A store's address WITHOUT its userinfo and without any option:
///   `neo4j://ada:pw@db:7687/app?key=id` is `neo4j://db:7687/app`.
///   A user and a password are how the store is read and no part of
///   what it is, and an option may be a secret itself (a token, a
///   signature). None is kept, so that no option has to be known for
///   a secret to stay out: a source is written into every output
///   that carries provenance.
/// - The keyword form of a PostgreSQL connection (`host=db user=ada
///   password=…`): the words that say where the store is, `host`,
///   `hostaddr`, `port` and `dbname`, and no other.
///
/// The kaiv export declares a mount's target so in its header. On
/// 0.77.0 it wrote the target as written, a store's user and
/// password with it (lang's finding S26 of 2026-12-04).
pub fn target_source(target: &str) -> String {
    let target = target.trim();
    // the keyword form has no path and no options of the mount's
    if target.starts_with("host=") || target.starts_with("hostaddr=") {
        return target
            .split_whitespace()
            .filter(|word| {
                word.split_once('=')
                    .is_some_and(|(key, _)| matches!(key, "host" | "hostaddr" | "port" | "dbname"))
            })
            .collect::<Vec<_>>()
            .join(" ");
    }
    // the readings written in front
    let mut path = target;
    while let Some((word, rest)) = path.split_once(':') {
        if !crate::source::READINGS.contains(&word) {
            break;
        }
        path = rest;
    }
    // A store's address: its scheme stands at the head of what the
    // readings leave, so nothing that opens a path or an option
    // stands before its `://`. (The first `://` anywhere was taken
    // for one: a file whose option holds a URL,
    // `web:mouseion?base=https://mouseion.example/`, was an address
    // of the scheme `mouseion?base=https`, and its source was the
    // target with its options, where a source keeps none. The cloud
    // review of 2026-12-18.)
    //
    // Its userinfo is found first, as the address is parted
    // (`target::login`): a password may hold the `/`, the `?` and the
    // `#` that would open what follows, and none of it is a part of
    // the source. (Cut at the first `?` or `#`, a password that held
    // one was written into `:source` up to it. Read as the mask reads
    // it, to the last `@` of the address, an `@` in a path or an
    // option beside a password took the host and the path with it:
    // `neo4j://u:pw@db:7687/app?key=a@b` was the store `neo4j://b`.
    // The cloud review of 2026-12-18.)
    if !path.starts_with('"')
        && let Some((scheme, rest)) = path.split_once("://")
        && !scheme.contains(['?', '#', '/', '\\', '"', ' '])
    {
        let rest = match crate::target::login(rest) {
            Some(info) => &rest[info.end + 1..],
            None => rest,
        };
        // (an option names no store, and neither does a fragment)
        let rest = rest.split(['?', '#']).next().unwrap_or(rest);
        return format!("{scheme}://{rest}");
    }
    // a file's path, its options set aside and its quotes taken off
    let (path, _) = target_and_options(path);
    unquoted_target(path).into_owned()
}

/// A target's path as an opener takes it to the disk: the quotes a
/// mount string keeps around a path that holds `?` taken off, `\"`
/// and `\\` inside read back. Any other path is itself.
pub fn unquoted_target(path: &str) -> std::borrow::Cow<'_, str> {
    let Some(inner) = path
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
    else {
        return std::borrow::Cow::Borrowed(path);
    };
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some(e @ ('"' | '\\')) => out.push(e),
                Some(e) => {
                    out.push('\\');
                    out.push(e);
                }
                None => out.push('\\'),
            },
            c => out.push(c),
        }
    }
    std::borrow::Cow::Owned(out)
}

/// A path as a mount string's target carries it: in quotes where it
/// holds a `?` (which would open the options) or a quote, and so
/// reads back as itself; bare otherwise.
pub fn requoted_target(path: &str) -> String {
    if !path.contains(['?', '"']) {
        return path.to_string();
    }
    let mut out = String::with_capacity(path.len() + 2);
    out.push('"');
    for c in path.chars() {
        if matches!(c, '"' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// The mount strings of a text that holds several, separated by
/// white space (a model's `mount` statement): a quoted target keeps
/// its spaces.
pub fn split_mount_strings(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = None;
    let mut quoted = false;
    let mut escaped = false;
    for (at, c) in text.char_indices() {
        if quoted {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                quoted = false;
            }
            continue;
        }
        if c.is_whitespace() {
            if let Some(s) = start.take() {
                out.push(&text[s..at]);
            }
            continue;
        }
        if start.is_none() {
            start = Some(at);
        }
        if c == '"' {
            quoted = true;
        }
    }
    if let Some(s) = start {
        out.push(&text[s..]);
    }
    out
}

#[cfg(test)]
mod source_tests {
    use super::target_source;

    /// A source names the file or the store, never how it is read.
    #[test]
    fn a_source_holds_no_userinfo_and_no_option() {
        for (target, source) in [
            ("shelf.json", "shelf.json"),
            ("shelf.json?format=json", "shelf.json"),
            ("text:notes.md?references=cmos", "notes.md"),
            ("corpus:text:a.txt", "a.txt"),
            ("\"what?.csv\"?delimiter=semicolon", "what?.csv"),
            ("git:repo", "git:repo"),
            // a store: the userinfo whole, the options whole
            ("neo4j://ada:pw@db:7687/app?key=id", "neo4j://db:7687/app"),
            ("neo4j://ada@db/app", "neo4j://db/app"),
            ("arango://ada:p@ss@host/db", "arango://host/db"),
            (
                "postgres://ada:pw@db.example.org/app?sslmode=require",
                "postgres://db.example.org/app",
            ),
            (
                "https://ada:pw@host/q?limit=5&access_token=abc#frag",
                "https://host/q",
            ),
            (
                "az://account/container?sas=sv%3D2024%26sig%3Dabc",
                "az://account/container",
            ),
            ("firebase://db.example?auth=s3cret", "firebase://db.example"),
            (
                "kafka://ada:pw@a:9092,b:9092?sasl=plain&tls=1",
                "kafka://a:9092,b:9092",
            ),
            // a password that holds `/`, `?` or `#` is no part of
            // the source, to its last letter
            ("neo4j://virgil:Made/Up7@db:7687/app", "neo4j://db:7687/app"),
            (
                "neo4j://virgil:Made?Up7@db:7687/app?key=id",
                "neo4j://db:7687/app",
            ),
            (
                "text:neo4j://virgil:Made#Up7@db:7687/app",
                "neo4j://db:7687/app",
            ),
            // a file whose option holds a URL is a file: the scheme
            // of an address stands at its head
            ("web:mouseion?base=https://mouseion.example/", "mouseion"),
            ("site.tar?base=https://example.org/", "site.tar"),
            ("notes/a.md?base=http://ada:pw@host/x", "notes/a.md"),
            // (a scheme behind a source's own word is one)
            (
                "sparql:http://ada:pw@host/query?limit=5",
                "sparql:http://host/query",
            ),
            // an `@` after the authority is the path's own, beside
            // a password too
            ("neo4j://u:pw@db:7687/app?key=a@b", "neo4j://db:7687/app"),
            (
                "imaps://ada:pw@host/Lists/dev@lists",
                "imaps://host/Lists/dev@lists",
            ),
            (
                "mongodb://u:pw@h1:27017,h2:27017/app?x=a@b",
                "mongodb://h1:27017,h2:27017/app",
            ),
            ("https://host/users/@ada", "https://host/users/@ada"),
            (
                "https://host:8443/users/@ada?x=1",
                "https://host:8443/users/@ada",
            ),
            // the keyword form of a PostgreSQL connection
            (
                "host=db.example.org port=5432 user=ada password=s3cret dbname=app sslmode=require",
                "host=db.example.org port=5432 dbname=app",
            ),
        ] {
            assert_eq!(target_source(target), source, "{target}");
        }
    }
}
