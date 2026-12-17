//! The regex test behind `==` and `!==`, its patterns compiled
//! once.

use crate::value::Value;
use regex::Regex;
use std::collections::HashMap;

thread_local! {
    /// Compiled-pattern memo. `==` predicates evaluate per node,
    /// and recompiling one pattern for every candidate made a
    /// workspace-wide regex filter ~10x its equality twin; a
    /// query's patterns are few, so the memo stays tiny. The
    /// `s///` command shares it: a Unicode class such as `\p{L}`
    /// compiles in about a millisecond, which over the seventy
    /// thousand words of a novel was a hundred seconds. `None`
    /// remembers a bad pattern (it never matches — no point
    /// re-failing per node).
    static REGEX_MEMO: std::cell::RefCell<HashMap<String, Option<Regex>>> =
        std::cell::RefCell::new(HashMap::new());
}

/// The compiled form of `pattern`, memoized; `None` for a bad
/// pattern. (`Regex` clones share the compiled program.)
pub(crate) fn compiled_regex(pattern: &str) -> Option<Regex> {
    REGEX_MEMO.with(|m| {
        let mut m = m.borrow_mut();
        if let Some(re) = m.get(pattern) {
            return re.clone();
        }
        // Bounded: a query whose patterns are data (one per node)
        // would otherwise grow the memo without limit.
        if m.len() >= 4_096 {
            m.clear();
        }
        let re = Regex::new(pattern).ok();
        m.insert(pattern.to_string(), re.clone());
        re
    })
}

/// Regex match: `a` (as text) against `b` (as pattern); `want` selects
/// match vs non-match. A bad pattern never matches.
pub(crate) fn regex_test(a: &Value, b: &Value, want: bool) -> bool {
    // A null subject or pattern doesn't participate — the match is
    // undefined, so null-propagate rather than stringifying to "":
    // a null pattern would otherwise compile to the empty regex and
    // match everything. `==` (want = true) yields false, `!==`
    // (want = false) yields true, mirroring `=` / `!=` on null.
    if matches!(a, Value::Null) || matches!(b, Value::Null) {
        return !want;
    }
    // A bytes value has no text for a regex to read (spec: Bytes):
    // it takes no part, as a null takes none.
    if matches!(a, Value::Bytes(_)) || matches!(b, Value::Bytes(_)) {
        return !want;
    }
    let pattern = b.to_string();
    match compiled_regex(&pattern) {
        Some(re) => re.is_match(&a.to_string()) == want,
        // A text read from the data that is no regular expression:
        // the comparison is false, as it was, and is told when the
        // run ends (NOT_A_PATTERN; it dropped the thread with no
        // word). A literal pattern is refused where the query is
        // read, so none arrives here.
        None => {
            crate::value::ambient::pattern_fault(
                crate::diagnostic::NOT_A_PATTERN,
                if want { "==" } else { "!==" },
                &pattern,
                Regex::new(&pattern).err().map(|e| regex_why(&e)),
            );
            false
        }
    }
}

/// Why a text is no regular expression, in the regex's own last
/// line (the first lines draw the pattern with a caret under it).
pub(crate) fn regex_why(e: &regex::Error) -> String {
    let text = e.to_string();
    text.lines()
        .last()
        .map(|l| l.trim().trim_start_matches("error: ").to_string())
        .unwrap_or(text)
}
