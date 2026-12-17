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
    "sas",
];

/// `target` with what is secret in it replaced by `***`: the
/// password of its userinfo (`scheme://user:***@host/…`) and the
/// value of an option that carries a secret (`?auth=***`). A target
/// with neither is returned as it is.
pub fn redact(target: &str) -> String {
    // The keyword form of a PostgreSQL connection (`host=db user=ada
    // password=…`, alone or after a mount's name): the password's
    // value, quoted or bare. (It was printed as written: the form
    // has no `://` and no `?`.)
    if !target.contains("://")
        && let Some(masked) = keyword_password_masked(target)
    {
        return masked;
    }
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

/// `target` with its credentials taken out, for a table that says
/// what a mount's name stands for (spec: The Provenance Layer, the
/// table of mounts: "its mount string without the credentials a
/// target carries"): the userinfo of its address
/// (`scheme://host/…`), an option that carries a secret, and the
/// `user=` and `password=` words of a PostgreSQL connection in
/// keyword form. The readings, the path and every other option
/// stay: they say how the source is read. [`redact`] masks a secret
/// where the target is quoted to its owner; this is the form that
/// leaves the run.
pub fn without_credentials(target: &str) -> String {
    if !target.contains("://") && (target.contains("password=") || target.contains("user=")) {
        // the keyword form: its words, less the two that are
        // credentials (a quoted value has no space in a connection
        // string that names a password)
        let kept: Vec<&str> = target
            .split_whitespace()
            .filter(|word| {
                // (a mount's name may stand before the first word,
                // `db=user=…`)
                !["user=", "password="]
                    .iter()
                    .any(|w| word.starts_with(w) || word.contains(&format!("={w}")))
            })
            .collect();
        return kept.join(" ");
    }
    let (head, rest) = match target.split_once("://") {
        Some((scheme, rest)) => (format!("{scheme}://"), rest),
        None => (String::new(), target),
    };
    // The userinfo ends at the last `@` before the first `/`, `?`
    // or `#` of the rest (a password may hold `@`).
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let rest = match (head.is_empty(), rest[..authority_end].rfind('@')) {
        (false, Some(at)) => &rest[at + 1..],
        _ => rest,
    };
    let Some((path, tail)) = rest.split_once('?') else {
        return format!("{head}{rest}");
    };
    let (query, fragment) = match tail.split_once('#') {
        Some((q, f)) => (q, Some(f)),
        None => (tail, None),
    };
    let options: Vec<&str> = query
        .split('&')
        .filter(|option| {
            let name = option.split_once('=').map_or(*option, |(name, _)| name);
            !SECRET_OPTIONS.contains(&name.to_ascii_lowercase().as_str())
        })
        .collect();
    let mut out = format!("{head}{path}");
    if !options.is_empty() {
        out.push('?');
        out.push_str(&options.join("&"));
    }
    if let Some(f) = fragment {
        out.push('#');
        out.push_str(f);
    }
    out
}

/// A text a host is about to print, with the value of every
/// `password=` word in it replaced: the last net under an error that
/// quotes a target it did not know for one. (A PostgreSQL target in
/// the keyword form that no opener took was read as a file, and the
/// refusal of the file quoted it whole, password and all.)
pub fn passwords_masked(text: &str) -> std::borrow::Cow<'_, str> {
    match keyword_password_masked(text) {
        Some(masked) => std::borrow::Cow::Owned(masked),
        None => std::borrow::Cow::Borrowed(text),
    }
}

/// `target` with the value of every `password=` word replaced, where
/// it has one: `None` for a target with no such word.
fn keyword_password_masked(target: &str) -> Option<String> {
    const WORD: &str = "password=";
    let mut out = String::with_capacity(target.len());
    let mut rest = target;
    let mut found = false;
    while let Some(at) = rest.find(WORD) {
        // a word of its own: at the start, or after a space or the
        // `=` of a mount's name
        let alone = rest[..at]
            .chars()
            .next_back()
            .is_none_or(|c| c.is_whitespace() || c == '=');
        let value = &rest[at + WORD.len()..];
        if !alone {
            out.push_str(&rest[..at + WORD.len()]);
            rest = value;
            continue;
        }
        // the value: to the closing quote, or to the next space
        let len = match value.strip_prefix('\'') {
            Some(quoted) => quoted.find('\'').map_or(value.len(), |end| end + 2),
            None => value.find(char::is_whitespace).unwrap_or(value.len()),
        };
        out.push_str(&rest[..at + WORD.len()]);
        out.push_str("***");
        rest = &value[len..];
        found = true;
    }
    out.push_str(rest);
    found.then_some(out)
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

/// The first option of a target's tail that its scheme does not
/// take, as the refusal's words, naming the options it takes (the
/// user's ruling of 2026-11-29, decision 10, relayed by lang:
/// "agreed on all three"; an option the scheme does not take is
/// refused, by every scheme). `None` where every option is one of
/// `takes`. A local mount refused such an option already; a remote
/// one read it as absent, so a misspelt `endpoint=` reached the real
/// service and a misspelt `since=` an unbounded read.
///
/// `options` is the tail after `?` (or `#`), `name=value` pairs
/// joined by `&`; a bare `name` is an option too. The words hold the
/// option's NAME and never its value: a misspelt `sas=` or `key=`
/// carries a secret, and no pattern knows a misspelling for one.
pub fn unknown_option(options: Option<&str>, takes: &[&str]) -> Option<String> {
    options?
        .split('&')
        .filter(|pair| !pair.is_empty())
        .find_map(|pair| {
            let name = pair.split_once('=').map_or(pair, |(name, _)| name);
            (!takes.contains(&name)).then(|| {
                let takes: Vec<String> = takes.iter().map(|t| format!("{t}=")).collect();
                format!(
                    "unknown option '{name}=': the target takes {}",
                    takes.join(", ")
                )
            })
        })
}

impl std::fmt::Display for Quoted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::{Quoted, passwords_masked, redact, unknown_option};

    #[test]
    fn a_password_in_a_printed_text_is_masked() {
        assert_eq!(
            passwords_masked(
                "reading localhost port=5432 user=ada password='o d e' dbname=shop\n\n\
                 Caused by:\n    No such file or directory (os error 2)"
            ),
            "reading localhost port=5432 user=ada password=*** dbname=shop\n\n\
             Caused by:\n    No such file or directory (os error 2)"
        );
        assert_eq!(
            passwords_masked("db=host=h password=iliad"),
            "db=host=h password=***"
        );
        // (a text with no such word is itself, and no copy is made)
        assert!(matches!(
            passwords_masked("no column 'password' (the columns: id, title)"),
            std::borrow::Cow::Borrowed(_)
        ));
    }

    /// An option the scheme does not take is named, with the ones it
    /// takes; every option of the list passes, a bare name too.
    #[test]
    fn an_option_the_scheme_does_not_take_is_named() {
        let takes = ["since", "until", "limit"];
        assert_eq!(unknown_option(None, &takes), None);
        assert_eq!(unknown_option(Some(""), &takes), None);
        assert_eq!(unknown_option(Some("since=1h&limit=10"), &takes), None);
        assert_eq!(unknown_option(Some("since"), &takes), None);
        assert_eq!(
            unknown_option(Some("since=1h&bogus=1"), &takes).as_deref(),
            Some("unknown option 'bogus=': the target takes since=, until=, limit=")
        );
        // a misspelling is an option it does not take
        assert_eq!(
            unknown_option(Some("sinse=1h"), &takes).as_deref(),
            Some("unknown option 'sinse=': the target takes since=, until=, limit=")
        );
        // the value never goes into the words: a misspelt secret's
        // option is named, and its value is not
        let why = unknown_option(Some("sass=s3cret"), &takes).unwrap();
        assert!(why.starts_with("unknown option 'sass=':") && !why.contains("s3cret"));
    }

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
        // the keyword form of a PostgreSQL connection
        assert_eq!(
            redact("host=db user=ada password=s3cret dbname=app"),
            "host=db user=ada password=*** dbname=app"
        );
        assert_eq!(
            redact("pg=host=db password='a b c' dbname=app"),
            "pg=host=db password=*** dbname=app"
        );
        assert_eq!(redact("host=db dbname=app"), "host=db dbname=app");
        assert_eq!(
            redact("az://account/container?sas=abc"),
            "az://account/container?sas=***"
        );
    }
}

#[cfg(test)]
mod credentials {
    use super::without_credentials;

    /// What leaves the run in a table of mounts holds no credential,
    /// and says how the source is read.
    #[test]
    fn a_mount_string_without_its_credentials() {
        for (written, said) in [
            ("shelf.json", "shelf.json"),
            ("text:book.atd?null=NA", "text:book.atd?null=NA"),
            (
                "neo4j://ada:s3cret@db:7687/app?key=id",
                "neo4j://db:7687/app?key=id",
            ),
            (
                "postgres://ada@db.example.org/app",
                "postgres://db.example.org/app",
            ),
            ("firebase://db?auth=TOKEN", "firebase://db"),
            (
                "az://store/box?sas=SIG&prefix=logs",
                "az://store/box?prefix=logs",
            ),
            (
                "host=db port=5432 user=ada password=s3=cret dbname=app",
                "host=db port=5432 dbname=app",
            ),
            // an `@` in a path is no userinfo
            ("notes/ada@home.json", "notes/ada@home.json"),
        ] {
            assert_eq!(without_credentials(written), said, "{written}");
        }
    }
}
