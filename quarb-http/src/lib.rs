//! The HTTP client the adapters share. Every request goes through
//! one agent per thread with a connection timeout and a read/write
//! timeout, so a service that stops answering fails the query with
//! a message instead of hanging it. `QUARB_HTTP_TIMEOUT` (seconds)
//! sets the read/write timeout; the connection timeout is 30 s.
//!
//! The offline switch lives here too, since this is the door to the
//! network: under `QUARB_OFFLINE=1` the agent resolves no name, and
//! under `QUARB_OFFLINE=localhost` only this machine's own
//! addresses; `QUARB_OFFLINE=0` is the switch off, as unset. A front-end refuses a target at the mount, in plain
//! words, with [`offline`], [`check_url`] and [`check_tool`]; the
//! resolver is what stands behind that for every request an adapter
//! makes later (a page of results, a link followed).

pub use ureq;

/// The variable of the offline switch.
pub const OFFLINE_VAR: &str = "QUARB_OFFLINE";

/// What `QUARB_OFFLINE` asks for: a gate's promise that a run reads
/// recorded data alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offline {
    /// Unset, or `QUARB_OFFLINE=0`: the network is reached as ever.
    Off,
    /// `QUARB_OFFLINE=1`: nothing on the network is reached, this
    /// machine's own addresses included.
    All,
    /// `QUARB_OFFLINE=localhost`: nothing but this machine's own
    /// addresses (a recorded server a gate started).
    Localhost,
}

/// The switch as the environment sets it: `1` on, `0` off (ruling
/// 2026-11-14: if 1 is true, 0 is false), `localhost` the middle
/// setting. Any other value, the empty one too, is an error, in the
/// words to print: a switch that fails closed does not guess at
/// `true` or `yes`.
pub fn offline() -> Result<Offline, String> {
    match std::env::var_os(OFFLINE_VAR) {
        None => Ok(Offline::Off),
        Some(v) => offline_from(&v.to_string_lossy()),
    }
}

/// [`offline`] for a value as written.
pub fn offline_from(value: &str) -> Result<Offline, String> {
    match value {
        "0" => Ok(Offline::Off),
        "1" => Ok(Offline::All),
        "localhost" => Ok(Offline::Localhost),
        other => Err(format!(
            "{OFFLINE_VAR}={other:?}: the switch takes 1 (nothing on the network is reached), \
             localhost (nothing but this machine's own addresses) or 0 (off: the network is \
             reached, as with the variable unset)"
        )),
    }
}

/// Whether a host, as a target writes it, is this machine: the name
/// `localhost`, or an address in 127.0.0.0/8 or `::1`. A name is
/// not resolved: another name for this machine is the network.
pub fn this_machine(host: &str) -> bool {
    let h = host.trim().trim_end_matches('.');
    let h = h
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(h);
    if h.eq_ignore_ascii_case("localhost") {
        return true;
    }
    match h.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(a)) => a.is_loopback(),
        Ok(std::net::IpAddr::V6(a)) => {
            a.is_loopback() || a.to_ipv4_mapped().is_some_and(|a| a.is_loopback())
        }
        Err(_) => false,
    }
}

/// The host a URL names, for the switch: the host the HTTP client
/// connects to. A page's address is asked of that client's own
/// parser ([`page_host`]), so the two never read it differently.
///
/// Any other text is nothing the client fetches. Its host is read
/// for the refusal's words, and read wide: what follows the last `@`
/// before the first `/` or `?`, a comma list of hosts, each with or
/// without its port. A text with no `://` is read as an authority
/// already. (An address of another scheme, `redis://`, `kafka://`,
/// is judged where it is mounted, by the reading its own client has:
/// `quarb-open`'s gate.)
///
/// (Every address was read here by one hand-written rule, the twin
/// of the engine's mask: a password to the last `@` of the whole
/// address. Right for a mask, which must never print a tail, and
/// wrong for a switch: beside a password,
/// `redis://:pw@remote.example?scan=a@localhost` named the host
/// `localhost` and passed, and the driver connected to
/// `remote.example`. The cloud review of 2026-12-18.)
pub fn url_hosts(url: &str) -> Vec<String> {
    if let Some(host) = page_host(url) {
        return vec![host];
    }
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = &rest[..rest.find(['/', '?']).unwrap_or(rest.len())];
    hosts_in(
        authority
            .rsplit_once('@')
            .map_or(authority, |(_, hosts)| hosts),
    )
}

/// The host of a page's address (`http://`, `https://`) as the HTTP
/// client reads it: its own parser is asked, so the host judged is
/// the host connected to whatever the address holds (a `\` for a
/// `/`, a host written in escapes or as one number, white space
/// before the scheme). `None` for any other text, and for one the
/// client does not read, which it does not fetch either.
fn page_host(url: &str) -> Option<String> {
    let read = agent().get(url).request_url().ok()?;
    matches!(read.scheme(), "http" | "https").then(|| {
        read.host()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_string()
    })
}

/// The hosts of a comma list (`b1:9092,b2:9092`), each without its
/// port: for a caller that has parted an address itself.
pub fn hosts_in(list: &str) -> Vec<String> {
    list.split(',').map(|h| host_of(h).to_string()).collect()
}

/// `host` of `host:port`, the brackets of an IPv6 literal kept off.
fn host_of(netloc: &str) -> &str {
    let n = netloc.trim();
    if let Some(rest) = n.strip_prefix('[') {
        return rest.split_once(']').map_or(rest, |(h, _)| h);
    }
    match n.rsplit_once(':') {
        Some((h, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => n,
    }
}

/// Why `hosts` may not be reached under `mode`, or `None` when they
/// may. An empty list or an empty host is refused under the switch:
/// what a driver falls back to is not written in the target.
pub fn refusal(mode: Offline, hosts: &[String]) -> Option<String> {
    match mode {
        Offline::Off => None,
        Offline::All => Some(format!(
            "{OFFLINE_VAR}=1 is set, and nothing on the network is reached under it \
             ({OFFLINE_VAR}=localhost lets this machine's own addresses through)"
        )),
        Offline::Localhost => {
            let outside = hosts.iter().find(|h| !this_machine(h));
            match outside {
                None if !hosts.is_empty() => None,
                Some(h) if !h.is_empty() => Some(format!(
                    "{OFFLINE_VAR}=localhost is set, and {h} is not this machine \
                     (localhost, 127.0.0.0/8 and ::1 are)"
                )),
                _ => Some(format!(
                    "{OFFLINE_VAR}=localhost is set, and the target names no host: \
                     write localhost for this machine"
                )),
            }
        }
    }
}

/// Whether a URL may be fetched under the switch: `Err` holds the
/// refusal's reason. The caller names the URL, with what is secret
/// in it replaced (`quarb::target::redact`): this crate does not
/// reach the engine, and quoted the URL whole.
pub fn check_url(url: &str) -> Result<(), String> {
    match refusal(offline()?, &url_hosts(url)) {
        None => Ok(()),
        Some(why) => Err(why),
    }
}

/// Whether a program that reaches a cloud (`gh`, `kubectl`, `az`,
/// `gcloud`) may be run under the switch: only when its stand-in
/// variable names a recorded one to run in its place. `instead`
/// says what else lets the caller through (a token variable), for
/// the message.
pub fn check_tool(tool: &str, stand_in: Option<&str>, instead: Option<&str>) -> Result<(), String> {
    let mode = offline()?;
    if mode == Offline::Off || stand_in.is_some_and(|v| std::env::var_os(v).is_some()) {
        return Ok(());
    }
    let value = if mode == Offline::All {
        "1"
    } else {
        "localhost"
    };
    let mut way = Vec::new();
    if let Some(v) = stand_in {
        way.push(format!("{v} names a recorded stand-in to run in its place"));
    }
    if let Some(i) = instead {
        way.push(i.to_string());
    }
    Err(format!(
        "{OFFLINE_VAR}={value} is set, and {tool} reaches the network, so it is not run{}",
        if way.is_empty() {
            String::new()
        } else {
            format!(" ({})", way.join("; "))
        }
    ))
}

/// The resolver behind every request: the standard one, under the
/// switch. A refusal is an I/O error whose text names the variable.
struct Guarded;

impl ureq::Resolver for Guarded {
    fn resolve(&self, netloc: &str) -> std::io::Result<Vec<std::net::SocketAddr>> {
        resolve_under(offline().map_err(std::io::Error::other)?, netloc)
    }
}

/// `netloc` (`host:port`) resolved under `mode`: refused by what is
/// written before any name is looked up, and under `localhost` held
/// to this machine's addresses after.
fn resolve_under(mode: Offline, netloc: &str) -> std::io::Result<Vec<std::net::SocketAddr>> {
    use std::net::ToSocketAddrs;
    if let Some(why) = refusal(mode, &[host_of(netloc).to_string()]) {
        return Err(std::io::Error::other(why));
    }
    let addrs: Vec<_> = netloc.to_socket_addrs()?.collect();
    if mode != Offline::Localhost {
        return Ok(addrs);
    }
    // the name was this machine's; so must its addresses be
    let own: Vec<_> = addrs
        .into_iter()
        .filter(|a| this_machine(&a.ip().to_string()))
        .collect();
    if own.is_empty() {
        return Err(std::io::Error::other(format!(
            "{OFFLINE_VAR}=localhost is set, and {netloc} resolves to no address of this machine"
        )));
    }
    Ok(own)
}

/// The read/write timeout, in seconds, unless `QUARB_HTTP_TIMEOUT`
/// says otherwise.
const DEFAULT_TIMEOUT_SECS: u64 = 120;

thread_local! {
    static AGENT: ureq::Agent = build();
}

fn build() -> ureq::Agent {
    let secs = std::env::var("QUARB_HTTP_TIMEOUT")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&s| s > 0)
        .unwrap_or(DEFAULT_TIMEOUT_SECS);
    ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(30))
        .timeout_read(std::time::Duration::from_secs(secs))
        .timeout_write(std::time::Duration::from_secs(secs))
        .resolver(Guarded)
        .build()
}

/// The shared agent: `quarb_http::agent().get(url).call()`.
pub fn agent() -> ureq::Agent {
    AGENT.with(|a| a.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_takes_three_values() {
        assert_eq!(offline_from("1"), Ok(Offline::All));
        assert_eq!(offline_from("localhost"), Ok(Offline::Localhost));
        // if 1 is true, 0 is false: the switch off, as unset
        assert_eq!(offline_from("0"), Ok(Offline::Off));
        for other in [
            "",
            "true",
            "false",
            "yes",
            "no",
            "loopback",
            "LOCALHOST",
            " 1",
            "00",
        ] {
            let e = offline_from(other).unwrap_err();
            assert!(
                e.contains("takes 1") && e.contains("localhost") && e.contains("or 0"),
                "{e}"
            );
        }
    }

    #[test]
    fn this_machine_is_told_by_what_is_written() {
        for h in [
            "localhost",
            "LOCALHOST",
            "localhost.",
            "127.0.0.1",
            "127.8.9.10",
            "::1",
            "[::1]",
            "::ffff:127.0.0.1",
        ] {
            assert!(this_machine(h), "{h}");
        }
        for h in [
            "",
            "example.org",
            "localhost.example.org",
            "10.0.0.1",
            "0.0.0.0",
            "192.168.1.1",
            "::",
            "128.0.0.1",
            "ithaca",
        ] {
            assert!(!this_machine(h), "{h}");
        }
    }

    #[test]
    fn a_url_names_its_hosts() {
        let hosts = |u: &str| url_hosts(u);
        assert_eq!(hosts("http://127.0.0.1:8080/logs?x=1"), ["127.0.0.1"]);
        assert_eq!(hosts("https://example.org"), ["example.org"]);
        assert_eq!(hosts("http://[::1]:9000/x"), ["::1"]);
        // an `@` in a path or a query is no userinfo
        assert_eq!(
            hosts("https://example.social:8443/@ada"),
            ["example.social"]
        );
        assert_eq!(
            hosts("https://u:p@remote.example/x?next=a@localhost"),
            ["remote.example"]
        );
        // no page's address: read wide, for the refusal's words
        assert_eq!(hosts("localhost:5000"), ["localhost"]);
        assert_eq!(hosts("redis:///0"), [""]);
        assert_eq!(hosts("b1:9092,b2:9092"), ["b1", "b2"]);
        assert_eq!(
            hosts("ftp://ada:pw@files.example/x@localhost"),
            ["files.example"]
        );
        assert_eq!(hosts("ftp://localhost#x@files.example/"), ["files.example"]);
    }

    /// The host the switch judges in a page's address is the host
    /// the HTTP client reads in it, whatever the address holds.
    #[test]
    fn a_pages_host_is_read_as_the_client_reads_it() {
        for (url, host) in [
            ("http://remote.example/x", "remote.example"),
            (
                "http://u:p@remote.example/x?next=a@localhost",
                "remote.example",
            ),
            // a `\` ends the authority as a `/` does
            ("http://remote.example\\@localhost/", "remote.example"),
            ("http://localhost\\@remote.example/", "localhost"),
            ("http:\\\\remote.example\\@localhost/", "remote.example"),
            ("http://remote.example#@localhost", "remote.example"),
            ("http://remote.example?@localhost", "remote.example"),
            ("http://localhost:80@remote.example/", "remote.example"),
            ("http://u:p%40x@remote.example:8080/", "remote.example"),
            ("http://[::1]:9000/notes/ada@home.json", "::1"),
            ("https://remote.example/a/b@localhost", "remote.example"),
            ("HTTP://Remote.Example/", "remote.example"),
            (" http://remote.example/@localhost", "remote.example"),
            // a host in escapes, and one written as a number
            ("http://%6cocalhost/", "localhost"),
            ("http://2130706433/", "127.0.0.1"),
        ] {
            assert_eq!(url_hosts(url), [host], "{url}");
            let read = ureq::get(url).request_url().expect(url);
            assert_eq!(
                read.host().trim_start_matches('[').trim_end_matches(']'),
                host,
                "{url}"
            );
        }
        // a text the client does not read as a page's address
        assert_eq!(page_host("redis://localhost:6379/0"), None);
        assert_eq!(page_host("localhost:9200"), None);
        assert_eq!(page_host("notes/ada.json"), None);
    }

    #[test]
    fn the_resolver_is_held_to_the_switch() {
        // refused by what is written: no name is looked up
        let e = resolve_under(Offline::All, "127.0.0.1:80").unwrap_err();
        assert!(e.to_string().contains("QUARB_OFFLINE=1"), "{e}");
        let e = resolve_under(Offline::Localhost, "db.example.org:5432").unwrap_err();
        assert!(
            e.to_string().contains("db.example.org is not this machine"),
            "{e}"
        );
        // this machine's own addresses resolve
        let own = resolve_under(Offline::Localhost, "127.0.0.1:8080").unwrap();
        assert_eq!(own, ["127.0.0.1:8080".parse().unwrap()]);
        assert!(
            !resolve_under(Offline::Localhost, "[::1]:8080")
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            resolve_under(Offline::Off, "127.0.0.1:8080").unwrap(),
            ["127.0.0.1:8080".parse().unwrap()]
        );
    }

    #[test]
    fn a_refusal_names_the_variable() {
        let h = |s: &str| vec![s.to_string()];
        assert_eq!(refusal(Offline::Off, &h("example.org")), None);
        assert_eq!(refusal(Offline::Localhost, &h("127.0.0.1")), None);
        let e = refusal(Offline::All, &h("127.0.0.1")).unwrap();
        assert!(
            e.contains("QUARB_OFFLINE=1") && e.contains("QUARB_OFFLINE=localhost"),
            "{e}"
        );
        let e = refusal(Offline::Localhost, &h("example.org")).unwrap();
        assert!(e.contains("example.org is not this machine"), "{e}");
        // every host of a list must be this machine
        let two = vec!["localhost".to_string(), "b2.example.org".to_string()];
        assert!(
            refusal(Offline::Localhost, &two)
                .unwrap()
                .contains("b2.example.org")
        );
        // no host written: refused, the way through said
        for none in [vec![], h("")] {
            let e = refusal(Offline::Localhost, &none).unwrap();
            assert!(e.contains("names no host"), "{e}");
        }
    }
}
