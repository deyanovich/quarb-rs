//! What an adapter may say about a target it refuses. A target
//! often carries credentials (`neo4j://ada:pw@db/app`), and an
//! error that quotes it would print them: in a terminal, a log, a
//! gate transcript. The password is replaced before the target is
//! quoted anywhere, and so is the value of an option that carries a
//! secret (`firebase://db?auth=…`).

/// The options of a target whose value is a secret, by name. A
/// mount's own options (`?key=name`, `?delimiter=semicolon`) are
/// not among them: `key` names a property in most adapters, and the
/// one adapter that takes an API key under that name scrubs its own.
const SECRET_OPTIONS: &[&str] = &[
    "auth",
    "token",
    "access_token",
    "password",
    "passwd",
    "secret",
    "sig",
    "signature",
    "apikey",
    "api_key",
];

/// `target` with what is secret in it replaced by `***`: the
/// password of its userinfo (`scheme://user:***@host/…`) and the
/// value of an option that carries a secret (`?auth=***`). A target
/// with neither is returned as it is.
pub fn redact(target: &str) -> String {
    let (head, rest) = match target.split_once("://") {
        Some((scheme, rest)) => (format!("{scheme}://"), rest),
        None => (String::new(), target),
    };
    // The userinfo ends at the last `@` before the first `/`, `?`
    // or `#` of the rest (a password may hold `@`).
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let rest = match rest[..authority_end].rfind('@') {
        Some(at) => match rest[..at].split_once(':') {
            Some((user, _)) => format!("{user}:***@{}", &rest[at + 1..]),
            None => rest.to_string(),
        },
        None => rest.to_string(),
    };
    // The options: after the first `?`, up to a `#`, joined by `&`.
    let Some((path, tail)) = rest.split_once('?') else {
        return format!("{head}{rest}");
    };
    let (query, fragment) = match tail.split_once('#') {
        Some((q, f)) => (q, Some(f)),
        None => (tail, None),
    };
    let options: Vec<String> = query
        .split('&')
        .map(|option| match option.split_once('=') {
            Some((name, _)) if SECRET_OPTIONS.contains(&name.to_ascii_lowercase().as_str()) => {
                format!("{name}=***")
            }
            _ => option.to_string(),
        })
        .collect();
    let mut out = format!("{head}{path}?{}", options.join("&"));
    if let Some(f) = fragment {
        out.push('#');
        out.push_str(f);
    }
    out
}

/// A target as an error may quote it. [`Quoted::of`] alone makes
/// one, and it takes what is secret out ([`redact`]): an adapter's
/// "malformed target" error holds a `Quoted`, so a target cannot be
/// put into an error's text as it was written.
///
/// (The adapters held a `String` there, and each had to remember
/// `redact`. Eighteen did not: `az://?sig=…` with no account was
/// refused with the signature in the message.)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quoted(String);

impl Quoted {
    /// `target`, or what an adapter says of one of its options
    /// (`since=5x: not a duration`), with what is secret replaced.
    pub fn of(target: &str) -> Self {
        Quoted(redact(target))
    }

    /// The text an error prints.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Quoted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::{Quoted, redact};

    /// What an error quotes is redacted where it is made, and a note
    /// on one option passes as it is.
    #[test]
    fn a_quoted_target_holds_no_secret() {
        assert_eq!(Quoted::of("az://?sig=s3cret").to_string(), "az://?sig=***");
        assert_eq!(
            Quoted::of("imaps://ada:pw@/INBOX").to_string(),
            "imaps://ada:***@/INBOX"
        );
        assert_eq!(
            Quoted::of("since=5x: not a duration (30m, 1h, 2d) or an ISO instant").as_str(),
            "since=5x: not a duration (30m, 1h, 2d) or an ISO instant"
        );
    }

    #[test]
    fn passwords_are_replaced_and_nothing_else() {
        assert_eq!(
            redact("neo4j://ada:pw@db:7474/app?key=name"),
            "neo4j://ada:***@db:7474/app?key=name"
        );
        assert_eq!(
            redact("arango://ada:p@ss@host/db"),
            "arango://ada:***@host/db"
        );
        assert_eq!(redact("mongodb://ada@host/db"), "mongodb://ada@host/db");
        assert_eq!(redact("sqlite.db"), "sqlite.db");
        assert_eq!(
            redact("ldap://host/dc=x?user=a:b@c"),
            "ldap://host/dc=x?user=a:b@c"
        );
        assert_eq!(redact("user:pw@host:1433/db"), "user:***@host:1433/db");
    }

    /// An option that carries a secret loses its value; a mount's own
    /// options keep theirs. (The offline gate and two adapters quoted
    /// `firebase://db?auth=…` whole.)
    #[test]
    fn a_secret_option_loses_its_value() {
        assert_eq!(
            redact("firebase://db.example?auth=s3cret"),
            "firebase://db.example?auth=***"
        );
        assert_eq!(redact("firebase://?auth=s3cret"), "firebase://?auth=***");
        assert_eq!(
            redact("https://ada:pw@host/q?limit=5&access_token=abc&key=name#frag"),
            "https://ada:***@host/q?limit=5&access_token=***&key=name#frag"
        );
        assert_eq!(
            redact("grain.csv?delimiter=semicolon&decimal=comma"),
            "grain.csv?delimiter=semicolon&decimal=comma"
        );
        assert_eq!(redact("x://h/p?Token=abc"), "x://h/p?Token=***");
    }
}
