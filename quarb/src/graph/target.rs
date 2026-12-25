//! What may be said of a target. A target often carries credentials
//! (`neo4j://ada:pw@db/app`), and a text that quotes it would print
//! them: in a terminal, a log, a gate transcript. What is secret is
//! replaced before a target is quoted anywhere: the password of an
//! address, the value of an option that carries a secret
//! (`firebase://db?auth=…`), the password of a connection written in
//! keywords (`host=db password=…`).
//!
//! The rule is kept in three places, and no text has to remember it:
//!
//! - [`masked`] reads ANY text and replaces what is secret in it. An
//!   error of the engine ([`crate::QuarbError`]) and a diagnostic
//!   ([`crate::diagnostic::Diagnostic`]) pass their words through it
//!   where they are made, and a host passes what it prints through
//!   it once more, for the words of an adapter's driver.
//! - [`Target`] holds a mount string's target and prints it masked.
//!   What an opener takes is asked for by name ([`Target::raw`]).
//! - [`unknown_option`] names an option and never writes its value:
//!   a misspelt secret's option has no name a pattern could know.
//!
//! (Each text that quoted a target had to remember [`redact`]. The
//! review of 2026-12-17 found eight that did not, in the released
//! 0.79.0, and four shapes of a secret that `redact` let pass.)

use std::borrow::Cow;

/// What a secret is replaced by.
const MASK: &str = "***";

/// The options of a target whose value is a secret, by name. A
/// mount's own options (`?key=name`, `?delimiter=semicolon`) are
/// not among them: `key` names a property in most adapters, and the
/// one adapter that takes an API key under that name scrubs its own.
///
/// (A token goes by more names than the list held: in a page's
/// address, where an option nobody listed keeps its value,
/// `?private_token=…` was printed whole and stood in `:source`. The
/// cloud review of 2026-12-18.)
const SECRET_OPTIONS: &[&str] = &[
    "auth",
    "token",
    "access_token",
    "refresh_token",
    "session_token",
    "private_token",
    "auth_token",
    "id_token",
    "oauth_token",
    "bearer_token",
    "password",
    "passwd",
    "secret",
    "client_secret",
    "sig",
    "signature",
    "apikey",
    "api_key",
    "api-key",
    "x-api-key",
    "sas",
    "x-amz-signature",
    "x-amz-security-token",
    "x-goog-signature",
];

/// The options whose value is never a secret: how a source is
/// read, where it is, how much of it. An option under ANY OTHER name
/// loses its value where a target is quoted, the secrets' own names
/// and every name nobody listed alike: a secret's option that is
/// misspelt (`?auht=…`, `?kee=…`) has no name a pattern could know,
/// and the text that quotes it would print it. The list holds what
/// the openers and the adapters take.
///
/// A page's own address is another matter (`https://…?v=2&page=3`):
/// its query is the site's, an open vocabulary where no name is a
/// misspelling of ours, and it says which page. There the secrets'
/// own names alone lose their values ([`in_a_pages_address`]). (The list of secrets
/// alone was asked. `a--b=shelf.json?kee=…` was refused for its
/// name with the value in the refusal's words.)
const PLAIN_OPTIONS: &[&str] = &[
    "account",
    "annotate",
    "anon",
    "autounit",
    "autounits",
    "base",
    "betweenness",
    "bytes",
    "cast",
    "catalog",
    "conllu",
    "crosslinks",
    "database",
    "dataset",
    "db",
    "decimal",
    "delimiter",
    "desm",
    "doc",
    "encoding",
    "endpoint",
    "fields",
    "filter",
    "format",
    "from",
    "graft",
    "graph",
    "headerrow",
    "hidden",
    "include",
    "internal",
    "key",
    "lang",
    "limit",
    "location",
    "milestones",
    "modernize",
    "mounted",
    "nodes",
    "notes",
    "null",
    "order",
    "output",
    "places",
    "prefix",
    "profile",
    "project",
    "query",
    "references",
    "region",
    "requests",
    "root",
    "rows",
    "sasl",
    "scan",
    "schema",
    "scheme",
    "sci",
    "sentences",
    "sep",
    "since",
    "site",
    "slugs",
    "sslmode",
    "sslrootcert",
    "syntax",
    "table",
    "text",
    "tls",
    "topics",
    "units",
    "until",
    "user",
    "workgroup",
];

/// Whether the option `key=` whose name opens at `name_from` is the
/// one adapter's that takes an API key under that name: a
/// spreadsheet's (`gsheet://ID?key=…`). Anywhere else `key` names a
/// property.
fn key_is_a_secret(text: &str, name_from: usize) -> bool {
    let word_from = text.as_bytes()[..name_from]
        .iter()
        .rposition(|c| is_space(*c))
        .map_or(0, |at| at + 1);
    text[word_from..name_from].contains("gsheet://")
}

/// Whether the option whose name opens at `name_from` stands in a
/// page's own address, `http://…` or `https://…`: the word it
/// stands in holds one.
fn in_a_pages_address(text: &str, name_from: usize) -> bool {
    let word_from = text.as_bytes()[..name_from]
        .iter()
        .rposition(|c| is_space(*c))
        .map_or(0, |at| at + 1);
    let word = &text[word_from..name_from];
    word.contains("http://") || word.contains("https://")
}

fn is_quote(b: u8) -> bool {
    matches!(b, b'\'' | b'"' | b'`')
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r')
}

/// The userinfo of an address, read in `rest` (what stands after
/// `://`): where its `@` is, and where its password opens when it
/// has one.
pub(crate) struct Userinfo {
    /// The `@` that ends the userinfo.
    pub end: usize,
    /// Where the password opens, after the `:` of `user:password`.
    pub password: Option<usize>,
}

/// Where the authority of `rest` ends: at the first `/`, `?` or `#`,
/// a bracketed IPv6 host (`[::1]`) passed over whole.
fn authority_end(rest: &str) -> usize {
    let from = match rest.strip_prefix('[') {
        Some(inside) => inside.find(']').map_or(0, |close| close + 2),
        None => 0,
    };
    rest[from..]
        .find(['/', '?', '#'])
        .map_or(rest.len(), |at| from + at)
}

/// Whether `authority` is a host and its port in digits, or several
/// in commas (Kafka's brokers, a replica set), EACH with its port:
/// the shape that holds no password. (A part with no port would
/// make a password of digits, a comma and any word such a list.)
fn names_hosts(authority: &str) -> bool {
    authority.split(',').all(|part| {
        let from = match part.strip_prefix('[') {
            Some(inside) => inside.find(']').map_or(0, |close| close + 2),
            None => 0,
        };
        part[from..]
            .split_once(':')
            .is_some_and(|(_, port)| port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit()))
    })
}

/// The userinfo of `rest`, where it has one.
///
/// A well-formed address has its userinfo before the first `/`, `?`
/// or `#`, and that is read first. A password is seldom written
/// well-formed, though: a generated one holds `/`, a typed one `#`,
/// `?` or `@`, and nobody escapes them. So wherever a password is
/// there, it runs to the LAST `@` of `rest`, whatever stands
/// between. That masks too much of an address whose path or query
/// holds an `@` of its own beside a password, and it never prints
/// the tail of one.
///
/// One shape is read as no password: `host:PORT` with no `@` before
/// the first `/`, `?` or `#`, the port in digits. A password of
/// digits alone that holds one of the three is the shape this
/// cannot tell from a port, and it is left as written.
pub(crate) fn userinfo(rest: &str) -> Option<Userinfo> {
    if is_a_hint(rest) {
        return None;
    }
    let authority = &rest[..authority_end(rest)];
    match authority.rfind('@') {
        Some(at) => match authority[..at].find(':') {
            Some(colon) => Some(Userinfo {
                end: rest.rfind('@').unwrap_or(at),
                password: Some(colon + 1),
            }),
            None => Some(Userinfo {
                end: at,
                password: None,
            }),
        },
        None => {
            // no `@` before the first `/`, `?` or `#`: a host, a host
            // and its port, several of them in commas, or a user and
            // a password that holds one of the three. (The port was
            // asked of what follows the FIRST colon, so a list of
            // brokers, `b1:9092,b2:9092`, was no host and its port,
            // and an `@` in an option after it read the brokers into
            // a password.)
            if names_hosts(authority) {
                return None;
            }
            let host_from = match authority.strip_prefix('[') {
                Some(inside) => inside.find(']').map_or(0, |close| close + 2),
                None => 0,
            };
            let colon = host_from + authority[host_from..].find(':')?;
            let end = rest.rfind('@')?;
            (end > colon).then_some(Userinfo {
                end,
                password: Some(colon + 1),
            })
        }
    }
}

/// The login an adapter's usage hint writes, before the hint's
/// `HOST`, in the three spellings the hints have: `expected
/// redis://[USER:PASS@]HOST[:PORT][/DB]`. It is the hint's own word
/// and no password, and it is printed as written. (The mask took
/// `PASS` for one: the hints of 0.79.0 said `[USER:PASS@]` and the
/// first masked build `[USER:***@]`. Lang's probes of 2026-12-17.)
const HINT_LOGINS: &[&str] = &["USER:PASS@HOST", "[USER:PASS@]HOST", "[USER[:PASS]@]HOST"];

fn is_a_hint(rest: &str) -> bool {
    HINT_LOGINS.iter().any(|hint| rest.starts_with(hint))
}

/// The userinfo of `rest` as an address is PARTED by it, which is
/// not always what is masked of it ([`userinfo`]).
///
/// An address written well-formed has its userinfo before the first
/// `/`, `?` or `#`, and there it ends at the last `@` of that
/// stretch: an `@` in the path or in an option is the path's or the
/// option's (`redis://:pw@host?scan=mail:*@*`, an IMAP directory
/// `Lists/dev@lists`). Where that stretch holds no `@`, a password
/// holds one of the three marks, and the userinfo runs to the last
/// `@` of `rest`, as the mask reads it.
///
/// (The parting took the mask's reading whole, to the last `@` of
/// `rest` wherever a password stood: right for a mask, which must
/// never print a tail, and wrong for a parting, which then read an
/// option that holds an `@` into the password. `?scam=a@b` beside a
/// password was refused by 0.79.0 as an option the scheme does not
/// take and passed the first build that masked. Found 2026-12-17
/// on the pin dev-8bbc4cb4.)
///
/// It is the reading for EVERY text that says where a store is: an
/// adapter's own parting ([`userinfo_of`]), the options' opening
/// ([`address_and_options`]), a source ([`crate::target_source`]),
/// the table of mounts ([`without_credentials`]) and the switch that
/// keeps a run on this machine (`quarb-open`'s gate). The mask's
/// wider reading is for a text that quotes an address and for
/// nothing else. (A source, the table of mounts and the switch read
/// by the mask: beside a password, an `@` in a path or an option
/// cut the host and the path away, `mongodb://u:pw@db.example/app?x=a@b`
/// was the store `mongodb://b`, and under the switch an option that
/// held `@localhost` passed any host for this machine. Seven
/// adapters cut their login at the last `@` of the address, another
/// reading again. The cloud review of 2026-12-18.)
pub(crate) fn login(rest: &str) -> Option<Userinfo> {
    if is_a_hint(rest) {
        return None;
    }
    let authority = &rest[..authority_end(rest)];
    match authority.rfind('@') {
        Some(at) => Some(Userinfo {
            end: at,
            password: authority[..at].find(':').map(|colon| colon + 1),
        }),
        None => userinfo(rest),
    }
}

/// The login of an address, read in `rest` (what stands after
/// `://`): the user and the password it logs in with, and what
/// stands after their `@`. No login: `rest` whole. It is the login
/// [`address_and_options`] parts an address after and the one
/// [`for_client`] encodes. (Oracle's adapter parted its own at the
/// FIRST `@`: a password that held one was cut there, and the
/// driver's refusal quoted its tail as a host's name. It asks
/// here.)
pub fn login_of(rest: &str) -> (Option<(&str, Option<&str>)>, &str) {
    match login(rest) {
        Some(info) => {
            let read = match info.password {
                Some(opens) => (&rest[..opens - 1], Some(&rest[opens..info.end])),
                None => (&rest[..info.end], None),
            };
            (Some(read), &rest[info.end + 1..])
        }
        None => (None, rest),
    }
}

/// The userinfo of an address as it is written, and what stands
/// after its `@`: [`login_of`] for an adapter that reads the user
/// and the password out of the userinfo by its own rule (a bind
/// name, an escape). No userinfo: `rest` whole.
pub fn userinfo_of(rest: &str) -> (Option<&str>, &str) {
    match login(rest) {
        Some(info) => (Some(&rest[..info.end]), &rest[info.end + 1..]),
        None => (None, rest),
    }
}

/// [`userinfo_of`] under a scheme that takes no address without a
/// login (Oracle's, SQL Server's): where the shared reading finds
/// none, a host and its port being what it reads (`u:123/45@host/db`,
/// a password of digits that holds a `/`), the userinfo runs to the
/// LAST `@` of `rest`. The adapter and the switch both ask here, so
/// the host the switch judges is the host the adapter connects to.
pub fn required_userinfo_of(rest: &str) -> Option<(&str, &str)> {
    match userinfo_of(rest) {
        (Some(userinfo), after) => Some((userinfo, after)),
        (None, _) => rest.rsplit_once('@'),
    }
}

/// A part of a userinfo as a client's parser reads it back: every
/// byte percent-encoded but the ones the generic syntax lets stand
/// in a userinfo's part (the unreserved and the sub-delimiters), a
/// `%` with its two hexadecimal digits left as the escape it is.
fn escaped(part: &str) -> Cow<'_, str> {
    let b = part.as_bytes();
    let stands = |at: usize| {
        let c = b[at];
        c.is_ascii_alphanumeric()
            || matches!(
                c,
                b'-' | b'.'
                    | b'_'
                    | b'~'
                    | b'!'
                    | b'$'
                    | b'&'
                    | b'\''
                    | b'('
                    | b')'
                    | b'*'
                    | b'+'
                    | b','
                    | b';'
                    | b'='
            )
            || (c == b'%'
                && b.get(at + 1).is_some_and(u8::is_ascii_hexdigit)
                && b.get(at + 2).is_some_and(u8::is_ascii_hexdigit))
    };
    if (0..b.len()).all(stands) {
        return Cow::Borrowed(part);
    }
    let mut out = String::with_capacity(part.len() + 8);
    for (at, c) in b.iter().enumerate() {
        if stands(at) {
            out.push(*c as char);
        } else {
            out.push_str(&format!("%{c:02X}"));
        }
    }
    Cow::Owned(out)
}

/// An address as a client's own parser must be handed it: the user
/// and the password percent-encoded, so that the client reads the
/// login the engine read ([`login_of`]) and holds no raw part of a
/// password to quote in a refusal of its own. An adapter whose
/// client parses the address (Redis, FalkorDB, MySQL, MongoDB) hands
/// it this.
///
/// (Each handed the address as written. A password is seldom
/// written well-formed, and the engine reads it whole, to its `@`;
/// the client's parser read a raw `?`, `#` or `/` in it as the end
/// of the authority. The address did not parse, so such a password
/// had no spelling that connected, and MongoDB's driver said why in
/// the password's own letters: `invalid server address u:wr: the
/// port must be an integer between 1 and 65535, got wr`, of a
/// password `wr?ng`. Lang's probes of 2026-12-17 on the pin
/// dev-8bbc4cb4; the review's P0 class.)
pub fn for_client(address: &str) -> Cow<'_, str> {
    let from = match address.split_once("://") {
        Some((scheme, _)) => scheme.len() + 3,
        None => 0,
    };
    let rest = &address[from..];
    let (Some((user, password)), _) = login_of(rest) else {
        return Cow::Borrowed(address);
    };
    let (user_written, password_written) = (escaped(user), password.map(escaped));
    let as_written = matches!(user_written, Cow::Borrowed(_))
        && password_written
            .as_ref()
            .is_none_or(|p| matches!(p, Cow::Borrowed(_)));
    if as_written {
        return Cow::Borrowed(address);
    }
    let login_len = user.len() + password.map_or(0, |p| p.len() + 1);
    let mut out = String::with_capacity(address.len() + 16);
    out.push_str(&address[..from]);
    out.push_str(&user_written);
    if let Some(p) = &password_written {
        out.push(':');
        out.push_str(p);
    }
    out.push_str(&rest[login_len..]);
    Cow::Owned(out)
}

/// [`for_client`] for a client whose parser ends the credentials at
/// the FIRST `@` of an address, wherever it stands (PostgreSQL's):
/// the login as [`for_client`] writes it, and every `@` after it
/// written `%40`, so that the one raw `@` the client meets is the
/// login's. Such a client reads the escape back wherever it reads a
/// value: the database's name, an option's.
///
/// (Handed the address as written, that client read
/// `postgres://localhost/app?application_name=a@db.example.org/x`
/// as the user `localhost/app?application_name=a` at the host
/// `db.example.org`: an `@` in an option moved the connection, and
/// the switch that keeps a run on this machine had read the host
/// `localhost`. A password that held an `@` was cut at it. Found
/// 2026-12-18 while the cloud review's first finding was mended.)
pub fn for_first_at_client(address: &str) -> Cow<'_, str> {
    let handed = for_client(address);
    let from = handed.find("://").map_or(0, |at| at + 3);
    // the login's `@`: what `for_client` writes of a login holds
    // none raw, so the first `@` of what is handed is the login's
    // where the address has a login
    let written_from = address.find("://").map_or(0, |at| at + 3);
    let after = match login(&address[written_from..]) {
        Some(_) => from + handed[from..].find('@').map_or(0, |at| at + 1),
        None => from,
    };
    if !handed[after..].contains('@') {
        return handed;
    }
    Cow::Owned(format!(
        "{}{}",
        &handed[..after],
        handed[after..].replace('@', "%40")
    ))
}

/// The password of the address whose `://` opens at `colon`, as the
/// bytes of `text` to replace. `whole` says that `text` is one
/// target and nothing else, so that the address runs to its end;
/// in any other text it runs to the next white space, and stops
/// before the quote that closes it where a quote opens it.
fn password_of_address(text: &str, colon: usize, whole: bool) -> Option<(usize, usize)> {
    let b = text.as_bytes();
    // the scheme: a letter, then letters, digits, `+`, `.`, `-`
    let mut scheme = colon;
    while scheme > 0
        && (b[scheme - 1].is_ascii_alphanumeric() || matches!(b[scheme - 1], b'+' | b'.' | b'-'))
    {
        scheme -= 1;
    }
    while scheme < colon && !b[scheme].is_ascii_alphabetic() {
        scheme += 1;
    }
    if scheme == colon {
        return None;
    }
    let after = colon + 3;
    if whole {
        let info = userinfo(&text[after..])?;
        return Some((after + info.password?, after + info.end));
    }
    // the quote that opens the word the address stands in, if one
    // does (`'db=neo4j://…'`)
    let opening = b[..scheme]
        .iter()
        .rev()
        .take_while(|c| !is_space(**c))
        .find(|c| is_quote(**c))
        .copied();
    let word_end = b[after..]
        .iter()
        .position(|c| is_space(*c))
        .map_or(text.len(), |at| after + at);
    let end = match opening {
        Some(q) => text[after..word_end]
            .rfind(q as char)
            .map_or(word_end, |at| after + at),
        None => word_end,
    };
    if let Some(info) = userinfo(&text[after..end]) {
        return Some((after + info.password?, after + info.end));
    }
    // a password that holds a space, in an address a quote opens:
    // the address runs to the quote that closes it
    let q = opening?;
    let line_end = text[after..].find('\n').map_or(text.len(), |at| after + at);
    let close = text[after..line_end]
        .char_indices()
        .find(|(at, c)| {
            *c == q as char
                && text[after + at + 1..]
                    .chars()
                    .next()
                    .is_none_or(|next| !next.is_alphanumeric())
        })
        .map(|(at, _)| after + at)?;
    let info = userinfo(&text[after..close])?;
    Some((after + info.password?, after + info.end))
}

/// The value of the option or of the keyword whose `=` stands at
/// `eq`, as the bytes of `text` to replace, where the name before
/// the `=` is one that carries a secret.
///
/// - An option of a target, after `?`, `&` or `#`: its value, to the
///   next `&`, white space or quote. Every option but the plain ones
///   ([`PLAIN_OPTIONS`]): a secret's option may be misspelt.
/// - A keyword whose name ends in `password` or `passwd`, wherever
///   it stands (`password=…`, `sslpassword=…`, `PGPASSWORD=…`,
///   `--password=…`, `Password=…;`): its value, in quotes or bare. A
///   bare value runs to the next white space, and in a text that is
///   more than one target to the next quote.
/// - A secret's option written alone or right after a quote
///   (`"token=…"`, as a refusal quotes a pair): its value.
fn secret_value(text: &str, eq: usize, whole: bool) -> Option<(usize, usize)> {
    let b = text.as_bytes();
    let mut name_from = eq;
    while name_from > 0
        && (b[name_from - 1].is_ascii_alphanumeric() || matches!(b[name_from - 1], b'_' | b'-'))
    {
        name_from -= 1;
    }
    if name_from == eq {
        return None;
    }
    let name = text[name_from..eq].to_ascii_lowercase();
    let before = name_from.checked_sub(1).map(|at| b[at]);
    let from = eq + 1;
    let value = &b[from..];
    let option_end = || {
        value
            .iter()
            .position(|c| *c == b'&' || is_space(*c) || is_quote(*c))
            .map_or(text.len(), |at| from + at)
    };
    let to = if matches!(before, Some(b'?' | b'&' | b'#')) {
        // an option of a target. In a text that is more than one
        // target it is one where its `?` or `&` stands inside a
        // word (`'data=shelf.json?kee=…'`), as a target's does.
        let inside_a_word = name_from
            .checked_sub(2)
            .is_some_and(|at| !is_space(b[at]) && !is_quote(b[at]));
        let unlisted = before != Some(b'#')
            && (whole || inside_a_word)
            && !PLAIN_OPTIONS.contains(&name.as_str())
            && !in_a_pages_address(text, name_from);
        let secret = SECRET_OPTIONS.contains(&name.as_str())
            || (name == "key" && key_is_a_secret(text, name_from))
            || unlisted;
        if !secret {
            return None;
        }
        option_end()
    } else if name.ends_with("password") || name.ends_with("passwd") {
        // (`'password='`, an option named with no value by a text
        // that quotes it: the quote closes the name's own)
        if before.is_some_and(is_quote) && value.first() == before.as_ref() {
            return None;
        }
        match value.first() {
            // a quoted value, its quotes with it. `\'` stands inside,
            // and so does a doubled quote before a letter or a digit
            // (`'it''s'`); a doubled quote before anything else is
            // the value's own and the one that closes a target
            // quoted around it (`'… password='m u p''`)
            Some(q @ (b'\'' | b'"')) => {
                let mut at = 1;
                loop {
                    match value.get(at) {
                        None => break text.len(),
                        Some(b'\\') => at += 2,
                        Some(c)
                            if c == q
                                && value.get(at + 1) == Some(q)
                                && value.get(at + 2).is_some_and(u8::is_ascii_alphanumeric) =>
                        {
                            at += 2
                        }
                        Some(c) if c == q => break from + at + 1,
                        Some(_) => at += 1,
                    }
                }
            }
            _ => value
                .iter()
                .position(|c| is_space(*c) || (!whole && is_quote(*c)))
                .map_or(text.len(), |at| from + at),
        }
    } else if before.is_none_or(is_quote) && SECRET_OPTIONS.contains(&name.as_str()) {
        option_end()
    } else {
        return None;
    };
    let to = to.min(text.len());
    (to > from).then_some((from, to))
}

/// The scan under [`masked`] and [`redact`].
fn masked_in(text: &str, whole: bool) -> Cow<'_, str> {
    let b = text.as_bytes();
    let mut out: Option<String> = None;
    let mut copied = 0;
    let mut at = 0;
    while at < b.len() {
        let found = match b[at] {
            b':' if b[at..].starts_with(b"://") => password_of_address(text, at, whole),
            b'=' => secret_value(text, at, whole),
            _ => None,
        };
        match found {
            // (a span the scan has passed is not replaced twice)
            Some((from, to)) if from >= copied && from >= at => {
                if &text[from..to] != MASK {
                    let out = out.get_or_insert_with(|| String::with_capacity(text.len()));
                    out.push_str(&text[copied..from]);
                    out.push_str(MASK);
                    copied = to;
                }
                at = to.max(at + 1);
            }
            _ => at += 1,
        }
    }
    match out {
        Some(mut out) => {
            out.push_str(&text[copied..]);
            Cow::Owned(out)
        }
        None => Cow::Borrowed(text),
    }
}

/// `text` with what is secret in it replaced by `***`, wherever it
/// stands: the password of an address (`scheme://user:***@host/…`),
/// the value of an option that carries a secret (`?auth=***`), the
/// password of a connection in keywords (`password=***`). A text
/// with none of them is returned as it is, and no copy is made.
///
/// A text of the engine passes through here where it is made (an
/// error, a diagnostic), and a host passes what it prints through
/// here once more: the words of an adapter's driver are not the
/// engine's, and an HTTP client's error opens with the URL it asked.
pub fn masked(text: &str) -> Cow<'_, str> {
    masked_in(text, false)
}

/// What an error says, masked: the error printed with its causes
/// (`{e:#}`), through [`masked`]. For a host that tells an error an
/// adapter raised.
pub fn masked_error(e: &dyn std::fmt::Display) -> String {
    masked(&format!("{e:#}")).into_owned()
}

/// `target` with what is secret in it replaced by `***`: the
/// password of its userinfo (`scheme://user:***@host/…`), the value
/// of an option that carries a secret (`?auth=***`), the password of
/// the keyword form. A target with none is returned as it is.
/// [`masked`] reads a text that holds a target among other words;
/// this reads one target, which may hold spaces of its own.
pub fn redact(target: &str) -> String {
    let masked = masked_in(target, true);
    if masked.contains("://") {
        return masked.into_owned();
    }
    // an address written with no scheme (`user:pw@host:1433/db`, as
    // an adapter holds it once its scheme is taken off)
    let authority = &masked[..masked.find(['/', '?', '#']).unwrap_or(masked.len())];
    if let Some(at) = authority.rfind('@')
        && let Some(colon) = authority[..at].find(':')
        && &masked[colon + 1..at] != MASK
    {
        return format!("{}{MASK}{}", &masked[..colon + 1], &masked[at..]);
    }
    masked.into_owned()
}

/// The words of a connection in keywords (`host=db user=ada
/// password='o d e'`): parted at white space, a value in single
/// quotes kept whole with the spaces it holds.
fn keyword_words(target: &str) -> Vec<&str> {
    let b = target.as_bytes();
    let mut words = Vec::new();
    let mut from = None;
    let mut quoted = false;
    let mut at = 0;
    while at < b.len() {
        match b[at] {
            b'\\' if quoted => at += 1,
            b'\'' => quoted = !quoted,
            c if is_space(c) && !quoted => {
                if let Some(start) = from.take() {
                    words.push(&target[start..at]);
                }
                at += 1;
                continue;
            }
            _ => {}
        }
        from.get_or_insert(at);
        at += 1;
    }
    if let Some(start) = from {
        words.push(&target[start..]);
    }
    words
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
        // credentials (a value in quotes is one word, spaces and all)
        let kept: Vec<&str> = keyword_words(target)
            .into_iter()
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
    // The userinfo, where the address has a scheme (an `@` in a
    // file's path is no userinfo), as the address is parted.
    let rest = match (head.is_empty(), login(rest)) {
        (false, Some(info)) => &rest[info.end + 1..],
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

/// A mount string's target: the readings, the address or the path,
/// and the options, as an opener takes them. It PRINTS MASKED, by
/// `{}` and by `{:?}` alike, so a refusal, a warning or a note that
/// quotes it prints no secret, and no text has to remember to mask
/// it. What an opener takes is asked for by name, [`Target::raw`]:
/// a line that writes `.raw()` into a text a person reads is the
/// line to look at.
#[derive(Clone, PartialEq, Eq, Hash, Default)]
pub struct Target(String);

impl Target {
    pub fn new(written: impl Into<String>) -> Self {
        Target(written.into())
    }

    /// The target as written, secrets and all: for an opener, for a
    /// comparison, for the key a session is found by. Never for a
    /// text a person reads.
    pub fn raw(&self) -> &str {
        &self.0
    }

    /// The target as written, given up whole. As [`Target::raw`].
    pub fn into_raw(self) -> String {
        self.0
    }

    /// The target as a text may quote it ([`redact`]).
    pub fn masked(&self) -> String {
        redact(&self.0)
    }

    /// The target as it leaves the run ([`without_credentials`]).
    pub fn without_credentials(&self) -> String {
        without_credentials(&self.0)
    }
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&redact(&self.0))
    }
}

impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Target({:?})", redact(&self.0))
    }
}

impl From<String> for Target {
    fn from(written: String) -> Self {
        Target(written)
    }
}

impl From<&str> for Target {
    fn from(written: &str) -> Self {
        Target(written.to_string())
    }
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

/// An address, parted into itself and its options: what stands
/// after `://`, or a whole target with its scheme. The options open
/// at the first `?` AFTER the userinfo ([`login`]), so a `?` that a
/// password holds is the password's, and an `@` that an option
/// holds is the option's. An adapter that parts its own address
/// asks here.
///
/// (Each adapter cut its address at the first `?` and took the
/// userinfo off after. A password that held a `?` was then cut in
/// two: the adapter refused its tail as an option it does not take,
/// the tail in the refusal's words, and the password had no
/// spelling that connected.)
pub fn address_and_options(address: &str) -> (&str, Option<&str>) {
    let from = match address.split_once("://") {
        Some((scheme, _)) => scheme.len() + 3,
        None => 0,
    };
    let from = from + login(&address[from..]).map_or(0, |info| info.end + 1);
    match address[from..].find('?') {
        Some(at) => (&address[..from + at], Some(&address[from + at + 1..])),
        None => (address, None),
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
            let name = option_name(pair);
            (!takes.contains(&name)).then(|| {
                let takes: Vec<String> = takes.iter().map(|t| format!("{t}=")).collect();
                // (what is written where a name is due is printed
                // only where it is a name: letters, digits, `_`,
                // `-`, `.`. Anything else is no option's name, and
                // may be a piece of the address read as one.)
                let named = if !name.is_empty()
                    && name
                        .chars()
                        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
                {
                    format!("unknown option '{name}='")
                } else {
                    "an option whose name is no name".to_string()
                };
                format!("{named}: the target takes {}", takes.join(", "))
            })
        })
}

/// The name of an option written `name=value`, or bare: what a
/// refusal of the option may print. Its value is not for a text: an
/// option that is refused may be a secret's, misspelt.
pub fn option_name(pair: &str) -> &str {
    pair.split_once('=').map_or(pair, |(name, _)| name)
}

/// An option as a refusal of it writes it: `name=` for one written
/// with a value, the bare name for one written bare. Never the
/// value ([`option_name`]).
pub fn option_written(pair: &str) -> &str {
    match pair.find('=') {
        Some(at) => &pair[..=at],
        None => pair,
    }
}

impl std::fmt::Display for Quoted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The first step of a mount's root: `scrolls` of `/scrolls/3`,
/// `Sheet 1` of `Sheet 1/3`. A root's steps are names as they are
/// written, with no quotes, a slash alone parting them. `None` for a
/// root with no step (`/`, the empty text). For a reader that builds
/// the one container a root names, a workbook's sheet.
pub fn first_step(root: &str) -> Option<String> {
    root.split('/')
        .find(|step| !step.is_empty())
        .map(str::to_string)
}

/// The name a target with none written takes beside other sources:
/// its file's stem, the readings in front and the options set aside.
/// `None` for a URL and for a source's own scheme (`kafka:topic`),
/// which give no file's name: beside other sources such a mount needs
/// a written one.
pub fn default_name(target: &str) -> Option<String> {
    let mut path = match crate::target_and_options(target) {
        (path, Some(_)) => path,
        _ => target,
    };
    while let Some((word, rest)) = path.split_once(':') {
        if !crate::source::READINGS.contains(&word) {
            break;
        }
        path = rest;
    }
    // `git:PATH` is a repository on disk: its directory names it
    let path = path.strip_prefix("git:").unwrap_or(path);
    // (a path in its quotes is named by the path inside them)
    let path = crate::unquoted_target(path);
    let path = path.as_ref();
    let schemed = path.split_once(':').is_some_and(|(word, _)| {
        word.len() >= 2 && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '+')
    });
    if schemed {
        return None;
    }
    std::path::Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
}

/// The name of the run's one source mounted alone, as a provenance
/// names it (the user's rulings of 2026-12-23: "For apex mounts, it
/// still needs to record the mount string, and I would use the same
/// mount name for the provenance string e.g. ?myfile with the myfile
/// = myfile.json defined in the mount-to-mount string resolution";
/// "agreed, ?stdin"): the name the source would take beside others
/// with none written ([`default_name`]), `stdin` for standard input,
/// and for a source that has no such name, a URL or a source named
/// by a scheme of its own, the first seven digits of the SHA-256 of
/// its mount string as the table of mounts holds it, its secrets
/// masked ([`redact`]). The seven digits are of the text: one source
/// written two ways has two names. They name a source in a
/// provenance alone: beside other sources such a mount still needs
/// a written name.
pub fn source_name(target: &str) -> String {
    match default_name(target) {
        Some(name) if name == "-" => "stdin".to_string(),
        Some(name) => name,
        None => crate::value::encoding::sha256_hex(redact(target).as_bytes())[..7].to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Quoted, Target, masked, masked_error, option_name, option_written, redact, unknown_option,
        without_credentials,
    };
    use std::borrow::Cow;

    /// The made-up secret of these tests: it is in no answer.
    const S: &str = "MadeUp7";

    #[test]
    fn a_password_in_a_printed_text_is_masked() {
        assert_eq!(
            masked(
                "reading localhost port=5432 user=ada password='o d e' dbname=shop\n\n\
                 Caused by:\n    No such file or directory (os error 2)"
            ),
            "reading localhost port=5432 user=ada password=*** dbname=shop\n\n\
             Caused by:\n    No such file or directory (os error 2)"
        );
        assert_eq!(masked("db=host=h password=iliad"), "db=host=h password=***");
        // (a text with no such word is itself, and no copy is made)
        assert!(matches!(
            masked("no column 'password' (the columns: id, title)"),
            Cow::Borrowed(_)
        ));
        assert!(matches!(
            masked("/books/*[::year > 1800] | %(title = ::title)"),
            Cow::Borrowed(_)
        ));
    }

    /// The four shapes the mask let pass in 0.79.0 (the review of
    /// 2026-12-17, graph B12), each in the text that printed it.
    #[test]
    fn the_four_shapes_that_passed() {
        // (d) a password that holds `#`, `/` or `?`
        for held in ["Made#Up7", "Made/Up7", "Made?Up7", "M@de/Up7", "Made Up7"] {
            let text = format!(
                "mount 's=neo4j://virgil:{held}@127.0.0.1:1/db': the root holds 's' already"
            );
            assert_eq!(
                masked(&text),
                "mount 's=neo4j://virgil:***@127.0.0.1:1/db': the root holds 's' already",
                "{held}"
            );
        }
        // (a) the keyword right after a reading's colon, and after
        // the `?` of a source read again
        assert_eq!(
            masked("the mount string 'pg:password=MadeUp7 host=127.0.0.1 port=1': no reading"),
            "the mount string 'pg:password=*** host=127.0.0.1 port=1': no reading"
        );
        assert_eq!(
            masked("name the source to re-read, 'mount NAME=?password=MadeUp7'; the sources: a"),
            "name the source to re-read, 'mount NAME=?password=***'; the sources: a"
        );
        // (b) a password in quotes that holds spaces, quoted again
        assert_eq!(
            masked("write './pg:host=h port=1 user=virgil password='m u p''"),
            "write './pg:host=h port=1 user=virgil password=***'"
        );
        // (c) an option after a path whose quotes hold a `?`
        assert_eq!(
            masked("'csv:\"nofile?x.csv\"?password=MadeUp7': 'csv:' is no reading"),
            "'csv:\"nofile?x.csv\"?password=***': 'csv:' is no reading"
        );
    }

    /// What 0.79.0 printed, text by text (the review's P0): none
    /// holds the secret once it is through the mask.
    #[test]
    fn the_texts_that_printed_a_secret() {
        for text in [
            // the MOUNT_NAME refusal
            format!(
                "mount 'a--b': no bare path step spells 'a--b'; name the source in letters \
                 ('data=postgres://user:{S}@127.0.0.1:1/db', read as '/data/…'): \
                 'a--b=postgres://user:{S}@127.0.0.1:1/db'"
            ),
            // a session's mount line
            format!(
                "'neo4j://virgil:{S}@127.0.0.1:1/app' gives no name to mount it under beside \
                 the other sources: write one, 'NAME=neo4j://virgil:{S}@127.0.0.1:1/app'"
            ),
            format!("name the source to re-read, 'mount NAME=?token={S}'; the sources: a, b"),
            // a pair a refusal quoted
            format!("unknown option \"password={S}\" on works.json"),
            format!("unknown option \"token={S}\" on works.json"),
            format!("unknown option \"sas={S}\" on works.json"),
            // an option under a name nobody listed, in a target that
            // a refusal quotes whole
            format!(
                "mount 'a--b': no bare path step spells 'a--b' ('data=shelf.json?kee={S}', \
                 read as '/data/…'): 'a--b=shelf.json?kee={S}'"
            ),
            format!("'mount db=firebase://127.0.0.1:1?auht={S}&limit=5' names no source"),
            format!("gsheet://1AbC?key={S}: the sheet did not answer"),
            // a URL read as a file, and a reading's refusal
            format!("reading http://u:{S}@127.0.0.1:1/x.json"),
            format!("web: takes a directory of pages, not http://u:{S}@127.0.0.1:1/x.html"),
            format!("reading 127.0.0.1 port=1 password={S} dbname=x"),
            // an HTTP client's error, which opens with the URL
            format!(
                "objstore: probing the bucket: http://127.0.0.1:1/acct/shelf?restype=container\
                 &comp=list&delimiter=/&prefix=&sig={S}: Connection Failed"
            ),
            format!("azz://127.0.0.1:1/c?sig={S}: no opener takes it"),
            // a connection in another notation, and the environment's
            format!("Server=db;User Id=sa;Password={S};Database=shop"),
            format!("PGPASSWORD={S} is set and the server refused it"),
            format!("psql --password={S} failed"),
        ] {
            let said = masked(&text);
            assert!(!said.contains(S), "{said}");
            assert!(said.contains("***"), "{said}");
        }
    }

    /// What is no secret stays as written.
    #[test]
    fn what_is_no_secret_stays() {
        for text in [
            // a host and its port, an `@` in the path or the query
            "https://example.social:8443/@ada",
            "ldap://host:389/dc=x?user=a:b@c",
            "ldap://host/dc=x?user=a:b@c",
            "http://[::1]:8080/notes/ada@home.json",
            // a user and no password
            "mongodb://ada@host/db?root=a@b",
            // the plain options of a target keep their values
            "fetching https://example.org/search?format=json&limit=5: 404",
            // a page's own address keeps its query: it says which page
            "fetching https://example.org/search?q=iliad&page=2&v=3: 404",
            "'md:https://quarb.org/notes?v=2': 'md:' is no reading",
            "text:book.atd?null=NA&notes=end&references=cmos",
            // an option that is no secret's, a file's name
            "grain.csv?delimiter=semicolon&decimal=comma",
            "notes/ada@home.json",
            "neo4j://db:7474/app?key=name",
            // a refusal that names an option and not its value
            "unknown option 'token=': the target takes since=, until=",
            // a query
            "/users/*[::token = \"x\"] | %(password = ::pw)",
        ] {
            assert!(matches!(masked(text), Cow::Borrowed(_)), "{text}");
            assert_eq!(redact(text), text);
        }
    }

    /// A text that is masked already is itself.
    #[test]
    fn the_mask_is_asked_twice_and_answers_once() {
        for text in [
            "neo4j://ada:pw@db:7474/app?token=abc",
            "host=db user=ada password='o d e' dbname=app",
            "s=https://ada:p@ss/w0rd@host/q?sig=abc&limit=5",
        ] {
            let once = masked(text).into_owned();
            assert_eq!(masked(&once), once, "{text}");
            assert!(matches!(masked(&once), Cow::Borrowed(_)), "{text}");
            let once = redact(text);
            assert_eq!(redact(&once), once, "{text}");
        }
    }

    /// An option's value is quoted where its name is a plain one,
    /// and only there. An option nobody listed may be a secret's,
    /// misspelt, and an option quoted by its name alone has no value
    /// to lose.
    #[test]
    fn an_option_nobody_listed_loses_its_value() {
        assert_eq!(redact("shelf.json?kee=MadeUp7"), "shelf.json?kee=***");
        assert_eq!(
            redact("firebase://db?auht=MadeUp7&limit=5"),
            "firebase://db?auht=***&limit=5"
        );
        assert_eq!(redact("?nul=NA"), "?nul=***");
        // a page's own address: the secrets' names alone
        assert_eq!(
            redact("https://example.org/feed?v=2&api_key=MadeUp7"),
            "https://example.org/feed?v=2&api_key=***"
        );
        assert_eq!(
            redact("web:https://example.org/feed?v=2"),
            "web:https://example.org/feed?v=2"
        );
        assert_eq!(redact("?null=NA"), "?null=NA");
        // one adapter takes an API key under `key`
        assert_eq!(redact("gsheet://1AbC?key=MadeUp7"), "gsheet://1AbC?key=***");
        assert_eq!(redact("neo4j://db/app?key=id"), "neo4j://db/app?key=id");
        // a text that names an option says nothing of a value
        for text in [
            "unknown option 'password=' on shelf.json — a file takes encoding=",
            "unknown option 'kee=' on shelf.json — a file takes encoding=",
            "unknown option \"password=\" on shelf.json",
        ] {
            assert!(matches!(masked(text), Cow::Borrowed(_)), "{text}");
        }
        // in a text, a `?` that stands alone is no target's
        assert!(matches!(
            masked("is the answer ?x=1 or ?y=2"),
            Cow::Borrowed(_)
        ));
    }

    /// An address is parted from its options after its userinfo: a
    /// `?` in a password opens no options.
    #[test]
    fn the_options_open_after_the_userinfo() {
        use super::address_and_options;
        for (address, parted) in [
            (
                "ada:pw@db:7474/app?key=id",
                ("ada:pw@db:7474/app", Some("key=id")),
            ),
            (
                "ada:Zq?MadeUp7@db/app?key=id",
                ("ada:Zq?MadeUp7@db/app", Some("key=id")),
            ),
            ("ada:Zq?MadeUp7@db/app", ("ada:Zq?MadeUp7@db/app", None)),
            (
                "neo4j://ada:Zq?MadeUp7@db/app?key=id",
                ("neo4j://ada:Zq?MadeUp7@db/app", Some("key=id")),
            ),
            ("db:7474/app?key=id", ("db:7474/app", Some("key=id"))),
            (
                "b1:9092,b2:9092?topics=a",
                ("b1:9092,b2:9092", Some("topics=a")),
            ),
            (
                "redis://:Zq?MadeUp7@127.0.0.1:6379/0?scan=10",
                ("redis://:Zq?MadeUp7@127.0.0.1:6379/0", Some("scan=10")),
            ),
            ("db/app", ("db/app", None)),
            // an `@` in an option is the option's, beside a password
            // or with none
            (
                "redis://:pw@127.0.0.1:6379?scan=mail:*@*",
                ("redis://:pw@127.0.0.1:6379", Some("scan=mail:*@*")),
            ),
            ("ada:pw@db/app?key=a@b", ("ada:pw@db/app", Some("key=a@b"))),
            ("db/app?key=a@b", ("db/app", Some("key=a@b"))),
            // and beside a list of hosts with their ports
            (
                "b1:9092,b2:9092?group=a@b",
                ("b1:9092,b2:9092", Some("group=a@b")),
            ),
            (
                "mongodb://h1:27017,h2:27017/app?x=a@b",
                ("mongodb://h1:27017,h2:27017/app", Some("x=a@b")),
            ),
        ] {
            assert_eq!(address_and_options(address), parted, "{address}");
        }
    }

    /// One login is read in one address, by every adapter that parts
    /// its own: the user, the password to the last `@` before the
    /// path, and what stands after.
    #[test]
    fn the_login_of_an_address() {
        use super::login_of;
        for (rest, read) in [
            (
                "u:pw@host:1521/db",
                (Some(("u", Some("pw"))), "host:1521/db"),
            ),
            // (Oracle's parted at the first `@`)
            (
                "u:Zq@Zk@127.0.0.1:1/db",
                (Some(("u", Some("Zq@Zk"))), "127.0.0.1:1/db"),
            ),
            ("u:Zq/Zk@host/db", (Some(("u", Some("Zq/Zk"))), "host/db")),
            (
                "u:Zq?Zk#x@host/db",
                (Some(("u", Some("Zq?Zk#x"))), "host/db"),
            ),
            (
                "ada@example.org:pw@host/INBOX",
                (Some(("ada@example.org", Some("pw"))), "host/INBOX"),
            ),
            ("u@host/db", (Some(("u", None)), "host/db")),
            // an `@` in the path beside a login is the path's
            (
                "ada:pw@host/Lists/dev@lists",
                (Some(("ada", Some("pw"))), "host/Lists/dev@lists"),
            ),
            ("host:1521/db", (None, "host:1521/db")),
            ("host/notes/ada@home", (None, "host/notes/ada@home")),
            ("[::1]:6379/0", (None, "[::1]:6379/0")),
            (
                "u:pw@[::1]:6379/0",
                (Some(("u", Some("pw"))), "[::1]:6379/0"),
            ),
            ("b1:9092,b2:9092", (None, "b1:9092,b2:9092")),
        ] {
            assert_eq!(login_of(rest), read, "{rest}");
        }
    }

    /// The userinfo as written, for an adapter that reads it by its
    /// own rule, and under a scheme that takes no address without a
    /// login.
    #[test]
    fn the_userinfo_of_an_address() {
        use super::{required_userinfo_of, userinfo_of};
        for (rest, read) in [
            ("sa:pw@h/db?schema=a@b", (Some("sa:pw"), "h/db?schema=a@b")),
            (
                "cn=admin,dc=tesslab,dc=org:pw@localhost:3890/dc=tesslab,dc=org",
                (
                    Some("cn=admin,dc=tesslab,dc=org:pw"),
                    "localhost:3890/dc=tesslab,dc=org",
                ),
            ),
            ("u:Zq/Zk@host/db@x", (Some("u:Zq/Zk@host/db"), "x")),
            ("u:pw@host/db@x", (Some("u:pw"), "host/db@x")),
            ("host:1433/db", (None, "host:1433/db")),
            ("u:123/45@host/db", (None, "u:123/45@host/db")),
        ] {
            assert_eq!(userinfo_of(rest), read, "{rest}");
        }
        for (rest, read) in [
            ("sa:pw@h/db?schema=a@b", Some(("sa:pw", "h/db?schema=a@b"))),
            ("sa:p?w@h/db", Some(("sa:p?w", "h/db"))),
            // a password of digits that holds a `/`
            ("u:123/45@host/db", Some(("u:123/45", "host/db"))),
            (
                "localhost:123/x@remote.example/svc",
                Some(("localhost:123/x", "remote.example/svc")),
            ),
            ("host:1433/db", None),
        ] {
            assert_eq!(required_userinfo_of(rest), read, "{rest}");
        }
    }

    /// A client's parser is handed the login percent-encoded, and an
    /// address that needs none of it as it is written.
    #[test]
    fn an_address_for_a_clients_parser() {
        use super::for_client;
        for (written, handed) in [
            (
                "mongodb://u:wr?ng@127.0.0.1:27017/music",
                "mongodb://u:wr%3Fng@127.0.0.1:27017/music",
            ),
            (
                "redis://:wr?ng@localhost:16379",
                "redis://:wr%3Fng@localhost:16379",
            ),
            (
                "mysql://root:a/b#c@127.0.0.1/music?socket=/run/mysqld.sock",
                "mysql://root:a%2Fb%23c@127.0.0.1/music?socket=/run/mysqld.sock",
            ),
            ("mongodb://u:Zq@Zk@h/db", "mongodb://u:Zq%40Zk@h/db"),
            ("mongodb://u:Zq:Zk@h/db", "mongodb://u:Zq%3AZk@h/db"),
            ("mongodb://u:Zq%Zk@h/db", "mongodb://u:Zq%25Zk@h/db"),
            ("mongodb://u:p w@h/db", "mongodb://u:p%20w@h/db"),
            ("mongodb://u:pä@h/db", "mongodb://u:p%C3%A4@h/db"),
            (
                "mongodb://ada@example.org:pw@h/db",
                "mongodb://ada%40example.org:pw@h/db",
            ),
            ("u:wr?ng@h/db", "u:wr%3Fng@h/db"),
        ] {
            assert_eq!(for_client(written), handed, "{written}");
        }
        for as_written in [
            // an escape is the escape it is
            "mongodb://u:wr%3Fng@h/db",
            "mongodb://u:p!$&'()*+,;=~._-9@h/db",
            "mongodb://u@h/db",
            "mongodb://h:27017/db?appName=a@b",
            "redis://127.0.0.1:6379/0",
            "redis://[::1]:6379/0",
            // an `@` in an option beside a login
            "redis://:pw@127.0.0.1:6379?scan=mail:*@*",
        ] {
            assert!(
                matches!(for_client(as_written), Cow::Borrowed(_)),
                "{as_written}: {}",
                for_client(as_written)
            );
        }
    }

    /// A client that ends the credentials at the first `@` meets one
    /// raw `@` at most, the login's.
    #[test]
    fn a_first_at_client_meets_the_logins_at_alone() {
        use super::for_first_at_client;
        for (written, handed) in [
            (
                "postgres://localhost/app?application_name=a@db.example.org/x",
                "postgres://localhost/app?application_name=a%40db.example.org/x",
            ),
            (
                "postgres://ada:pw@localhost/app?application_name=a@b",
                "postgres://ada:pw@localhost/app?application_name=a%40b",
            ),
            (
                "postgres://ada:Zq@Zk@localhost/app@x",
                "postgres://ada:Zq%40Zk@localhost/app%40x",
            ),
            (
                "postgres://ada:Zq/Zk@localhost/app",
                "postgres://ada:Zq%2FZk@localhost/app",
            ),
            (
                "postgres://localhost:5432/notes@home",
                "postgres://localhost:5432/notes%40home",
            ),
        ] {
            assert_eq!(for_first_at_client(written), handed, "{written}");
        }
        for as_written in [
            "postgres://ada:pw@localhost:5432/app?sslmode=disable",
            "postgres://localhost/app",
            "postgres:///app?host=/run/postgresql",
        ] {
            assert!(
                matches!(for_first_at_client(as_written), Cow::Borrowed(_)),
                "{as_written}: {}",
                for_first_at_client(as_written)
            );
        }
    }

    /// The other names a token goes by, in a page's address, where
    /// an option nobody listed keeps its value.
    #[test]
    fn a_tokens_other_names_are_secrets() {
        for name in [
            "private_token",
            "auth_token",
            "id_token",
            "oauth_token",
            "bearer_token",
            "api-key",
            "x-api-key",
            "PRIVATE_TOKEN",
        ] {
            let target = format!("https://host/q?page=2&{name}=Zq7MadeUp");
            assert_eq!(
                redact(&target),
                format!("https://host/q?page=2&{name}=***"),
                "{name}"
            );
            assert_eq!(
                without_credentials(&target),
                "https://host/q?page=2",
                "{name}"
            );
        }
        // and what says which page stays
        let page = "https://host/q?page=2&next_page_token=abc&v=3";
        assert_eq!(redact(page), page);
        assert_eq!(without_credentials(page), page);
    }

    /// A usage hint's login is the hint's own word.
    #[test]
    fn a_hints_placeholder_is_no_password() {
        for hint in [
            "redis target: unknown option 'scam=': the target takes scan= (expected redis://[USER:PASS@]HOST[:PORT][/DB])",
            "expected neo4j://[USER:PASS@]HOST[:7474][/DBNAME][?key=PROP]",
            "expected age://[USER[:PASS]@]HOST[:PORT]/DB/GRAPH[?key=PROP]",
            "expected mssql://USER:PASS@HOST[:PORT]/DATABASE[?schema=NAME]",
            "oracle://USER:PASS@HOST[:PORT]/SERVICE.",
        ] {
            assert_eq!(masked(hint), hint);
        }
        // and the address beside the hint loses its password
        assert_eq!(
            masked("arango://u:Zq7Made@h:1/db (expected arango://[USER:PASS@]HOST[:8529]/DB)"),
            "arango://u:***@h:1/db (expected arango://[USER:PASS@]HOST[:8529]/DB)"
        );
        // a password that opens with the hint's word is a password,
        // and so is the hint's word before a host that is one
        assert_eq!(
            redact("mssql://USER:PASSword1@h/db"),
            "mssql://USER:***@h/db"
        );
        assert_eq!(
            redact("mssql://USER:PASS@db1/app"),
            "mssql://USER:***@db1/app"
        );
    }

    /// A password runs to the last `@` of its address: nothing of it
    /// is printed, whatever it holds.
    #[test]
    fn a_password_runs_to_the_last_at() {
        assert_eq!(
            redact("postgres://u:aB3/xY+z==@host/db"),
            "postgres://u:***@host/db"
        );
        assert_eq!(
            redact("mssql://sa:top?tail@host/db"),
            "mssql://sa:***@host/db"
        );
        assert_eq!(
            redact("imaps://ada@example.org:pw@host/INBOX"),
            "imaps://ada@example.org:***@host/INBOX"
        );
        assert_eq!(redact("neo4j://u:p w@h/db"), "neo4j://u:***@h/db");
        // (too much is masked where the path holds an `@` of its own
        // beside a password, and nothing of the password is printed)
        assert_eq!(
            redact("imaps://ada:pw@host/Lists/dev@lists"),
            "imaps://ada:***@lists"
        );
    }

    #[test]
    fn an_error_and_its_causes_are_masked() {
        struct Said;
        impl std::fmt::Display for Said {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "connecting to bolt://ada:{S}@db: refused")
            }
        }
        assert_eq!(
            masked_error(&Said),
            "connecting to bolt://ada:***@db: refused"
        );
    }

    /// A target prints masked, whichever way it is printed, and is
    /// given whole to an opener.
    #[test]
    fn a_target_prints_masked() {
        let target = Target::new(format!("neo4j://ada:{S}@db:7687/app?key=id"));
        assert_eq!(target.to_string(), "neo4j://ada:***@db:7687/app?key=id");
        assert_eq!(
            format!("{target:?}"),
            "Target(\"neo4j://ada:***@db:7687/app?key=id\")"
        );
        assert_eq!(
            format!("'{target}' gives no name"),
            "'neo4j://ada:***@db:7687/app?key=id' gives no name"
        );
        assert_eq!(target.raw(), format!("neo4j://ada:{S}@db:7687/app?key=id"));
        assert_eq!(target.without_credentials(), "neo4j://db:7687/app?key=id");
        let again = Target::new(format!("?token={S}"));
        assert_eq!(format!("mount NAME={again}"), "mount NAME=?token=***");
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
        assert_eq!(option_name("sass=s3cret"), "sass");
        assert_eq!(option_name("strict"), "strict");
        assert_eq!(option_written("sass=s3cret"), "sass=");
        assert_eq!(option_written("strict"), "strict");
        // what stands where a name is due and is no name is not
        // printed: it may be the tail of a password
        let why = unknown_option(Some("MadeUp7@127.0.0.1:1/db"), &takes).unwrap();
        assert_eq!(
            why,
            "an option whose name is no name: the target takes since=, until=, limit="
        );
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
        assert_eq!(
            redact("host=db password='it\\'s' dbname=app"),
            "host=db password=*** dbname=app"
        );
        assert_eq!(
            redact("Server=db;Password='it''s';Database=shop"),
            "Server=db;Password=***;Database=shop"
        );
        assert_eq!(redact("host=db dbname=app"), "host=db dbname=app");
        assert_eq!(
            redact("az://account/container?sas=abc"),
            "az://account/container?sas=***"
        );
    }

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
            // a password in quotes that holds spaces is one word
            (
                "host=db port=5432 user=ada password='my s3cret' dbname=app",
                "host=db port=5432 dbname=app",
            ),
            // a password that holds `/`, `#`, `?`
            ("neo4j://virgil:Made/Up7@db:7687/app", "neo4j://db:7687/app"),
            ("neo4j://virgil:Made#Up7@db:7687/app", "neo4j://db:7687/app"),
            ("neo4j://virgil:Made?Up7@db:7687/app", "neo4j://db:7687/app"),
            // an `@` in a path or an option beside a password is the
            // path's or the option's: the host and the path stay
            (
                "mongodb://u:pw@db.example/app?x=a@b",
                "mongodb://db.example/app?x=a@b",
            ),
            (
                "imaps://ada:pw@host/Lists/dev@lists",
                "imaps://host/Lists/dev@lists",
            ),
            // an `@` in a path is no userinfo
            ("notes/ada@home.json", "notes/ada@home.json"),
            (
                "http://host:8080/notes/ada@home.json",
                "http://host:8080/notes/ada@home.json",
            ),
        ] {
            assert_eq!(without_credentials(written), said, "{written}");
        }
    }

    /// The name a provenance gives a source mounted alone: the name
    /// it would take beside others, `stdin` for standard input, and
    /// seven characters of the SHA-256 of the mount string, its
    /// secrets masked, where it has no such name.
    #[test]
    fn the_name_of_a_source_mounted_alone() {
        use super::{default_name, source_name};
        for (target, name) in [
            ("shelf.json", "shelf"),
            ("notes/shelf.json", "shelf"),
            ("site.tar.gz", "site.tar"),
            ("text:proem.txt", "proem"),
            ("lit:koine:proem.txt", "proem"),
            ("t.csv?null=N.A", "t"),
            ("works.db", "works"),
            ("git:repos/iliad", "iliad"),
            ("dir/", "dir"),
            ("-", "stdin"),
            ("stdin", "stdin"),
        ] {
            assert_eq!(source_name(target), name, "{target}");
        }
        // a URL and a source's own scheme give no file's name
        for target in [
            "https://example.org/shelf.json",
            "postgres://ada@db.example/library",
            "kafka:topic",
        ] {
            assert_eq!(default_name(target), None, "{target}");
            let name = source_name(target);
            assert_eq!(name.len(), 7, "{target}: {name}");
            assert!(
                name.bytes().all(|b| b.is_ascii_hexdigit()),
                "{target}: {name}"
            );
        }
        // the digits are of the mount string as the table of mounts
        // holds it: a password in it moves nothing
        assert_eq!(
            source_name("postgres://ada:made-up@db.example/library"),
            source_name("postgres://ada:other@db.example/library")
        );
        assert_ne!(
            source_name("postgres://ada@db.example/library"),
            source_name("postgres://ada@db.example/archive")
        );
        // (held to the system's `sha256sum` of the text)
        assert_eq!(source_name("kafka:topic"), "2206e08");
    }
}
