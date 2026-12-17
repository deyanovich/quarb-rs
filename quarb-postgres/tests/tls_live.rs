//! `sslmode` and `sslrootcert` against live servers, each case held
//! to what PostgreSQL's own client does on it (libpq 18.6, run on the
//! same servers on 2026-12-16; the user's ruling IM34), and to the
//! warning where the client is silent (AS257, AS258).
//!
//! Gated on the TLS stand-ins: five PostgreSQL servers on 127.0.0.1,
//! database `shop`, user `postgres`: a self-signed certificate
//! (15433), one signed by a private authority (15434), one that gives
//! its host only as a common name (15435), a server that refuses
//! plaintext (15436) and one with TLS off (15437). Set
//! `QUARB_PGTLS_PASSWORD` and `QUARB_PGTLS_DIR` (the directory of
//! their certificates: `self/server.crt`, `ca/ca.crt`,
//! `cn/server.crt`, `other-root.crt`, an `unreadable.crt` of mode 000,
//! an `empty.crt`, and no `missing.crt`) and run with
//! `cargo test -p quarb-postgres --test tls_live -- --ignored`.

use quarb_postgres::tls;

/// What a case answers.
#[derive(Debug, PartialEq)]
enum Said {
    /// Connected, under TLS or not.
    Encrypted(bool),
    /// Refused, in words that hold this.
    Refused(&'static str),
}
use Said::{Encrypted, Refused};

/// A connection under `options` to the stand-in at `port`: whether it
/// is encrypted, as the server says, or why there is none; and what
/// was raised. On a thread of its own, since a server is told of once.
fn ask(host: &'static str, port: u16, options: String) -> (Result<bool, String>, Vec<String>) {
    std::thread::spawn(move || {
        let password = std::env::var("QUARB_PGTLS_PASSWORD").expect("QUARB_PGTLS_PASSWORD");
        let password = match host {
            "wrong" => "no such password".to_string(),
            _ => password,
        };
        let host = match host {
            "wrong" => "localhost",
            host => host,
        };
        let quoted = password.replace('\\', "\\\\").replace('\'', "\\'");
        // (the ports are bound to 127.0.0.1 alone: the name is the
        // certificate's, the address the connection's)
        let config = format!(
            "host={host} hostaddr=127.0.0.1 port={port} dbname=shop user=postgres \
             password='{quoted}' connect_timeout=5 {options}"
        );
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let said = rt.block_on(async {
            let client = tls::connect_by(&config).await.map_err(|e| match e {
                tls::ConnectError::Server(e) => tls::sentence(&e),
                tls::ConnectError::Options(why) => why,
            })?;
            let row = client
                .query_one(
                    "select ssl from pg_stat_ssl where pid = pg_backend_pid()",
                    &[],
                )
                .await
                .map_err(|e| e.to_string())?;
            Ok(row.get::<_, bool>(0))
        });
        let told = quarb::take_at_mount().iter().map(|d| d.line()).collect();
        (said, told)
    })
    .join()
    .unwrap()
}

#[test]
#[ignore = "needs the TLS stand-ins: QUARB_PGTLS_PASSWORD, QUARB_PGTLS_DIR"]
fn the_modes_against_live_servers() {
    let dir = std::env::var("QUARB_PGTLS_DIR").expect("QUARB_PGTLS_DIR");
    let root = |file: &str| format!("sslrootcert={dir}/{file}");
    let (own, other, ca, cn) = (
        root("self/server.crt"),
        root("other-root.crt"),
        root("ca/ca.crt"),
        root("cn/server.crt"),
    );
    let (missing, unreadable, empty) = (
        root("missing.crt"),
        root("unreadable.crt"),
        root("empty.crt"),
    );
    // what is told where the client is silent
    const UNCHECKED: &str = "is not checked: the root certificate file";
    const FAILED: &str = "is not encrypted: its certificate failed the check";
    const UNCHECKABLE: &str = "is not encrypted: its certificate could not be checked";
    const BAD: &str = "none of the root certificates";
    let with = |mode: &str, root: &str| format!("sslmode={mode} {root}");
    let cases: Vec<(&str, u16, String, Said, Option<&str>)> = vec![
        // a self-signed certificate
        (
            "localhost",
            15433,
            "sslmode=disable".into(),
            Encrypted(false),
            None,
        ),
        (
            "localhost",
            15433,
            "sslmode=prefer".into(),
            Encrypted(true),
            None,
        ),
        ("localhost", 15433, String::new(), Encrypted(true), None),
        (
            "localhost",
            15433,
            "sslmode=require".into(),
            Encrypted(true),
            None,
        ),
        (
            "localhost",
            15433,
            with("require", &own),
            Encrypted(true),
            None,
        ),
        // (a root file is checked against wherever it exists)
        (
            "localhost",
            15433,
            with("require", &other),
            Refused(BAD),
            None,
        ),
        (
            "localhost",
            15433,
            with("prefer", &other),
            Encrypted(false),
            Some(FAILED),
        ),
        (
            "localhost",
            15433,
            with("allow", &other),
            Encrypted(false),
            None,
        ),
        (
            "localhost",
            15433,
            with("require", &missing),
            Encrypted(true),
            Some(UNCHECKED),
        ),
        (
            "localhost",
            15433,
            with("prefer", &missing),
            Encrypted(true),
            Some(UNCHECKED),
        ),
        (
            "localhost",
            15433,
            with("verify-ca", &missing),
            Refused("missing.crt\" does not exist"),
            None,
        ),
        (
            "localhost",
            15433,
            with("require", &unreadable),
            Refused("could not read root certificate file"),
            None,
        ),
        (
            "localhost",
            15433,
            with("prefer", &unreadable),
            Encrypted(false),
            Some(UNCHECKABLE),
        ),
        (
            "localhost",
            15433,
            with("prefer", &empty),
            Encrypted(false),
            Some(UNCHECKABLE),
        ),
        (
            "localhost",
            15433,
            with("verify-ca", &own),
            Encrypted(true),
            None,
        ),
        (
            "localhost",
            15433,
            with("verify-full", &own),
            Encrypted(true),
            None,
        ),
        (
            "127.0.0.1",
            15433,
            with("verify-full", &own),
            Encrypted(true),
            None,
        ),
        (
            "localhost",
            15433,
            "sslrootcert=system".into(),
            Refused(BAD),
            None,
        ),
        (
            "localhost",
            15433,
            "sslmode=require sslrootcert=system".into(),
            Refused("weak sslmode \"require\" may not be used with sslrootcert=system"),
            None,
        ),
        // signed by a private authority
        (
            "localhost",
            15434,
            with("verify-full", &ca),
            Encrypted(true),
            None,
        ),
        (
            "localhost",
            15434,
            with("verify-full", &other),
            Refused(BAD),
            None,
        ),
        (
            "localhost",
            15434,
            with("prefer", &other),
            Encrypted(false),
            Some(FAILED),
        ),
        // the host only as a common name: the client takes it under
        // `verify-full`, and here it is refused in words
        (
            "localhost",
            15435,
            with("verify-ca", &cn),
            Encrypted(true),
            None,
        ),
        (
            "localhost",
            15435,
            with("verify-full", &cn),
            Refused("only as a common name, \"localhost\""),
            None,
        ),
        // plaintext refused by the server
        (
            "localhost",
            15436,
            "sslmode=disable".into(),
            Refused("no pg_hba.conf entry"),
            None,
        ),
        (
            "localhost",
            15436,
            "sslmode=allow".into(),
            Encrypted(true),
            None,
        ),
        (
            "localhost",
            15436,
            "sslmode=prefer".into(),
            Encrypted(true),
            None,
        ),
        (
            "localhost",
            15436,
            with("prefer", &other),
            Refused(BAD),
            None,
        ),
        // TLS off: nothing is checked, and nothing is told
        (
            "localhost",
            15437,
            "sslmode=prefer".into(),
            Encrypted(false),
            None,
        ),
        (
            "localhost",
            15437,
            with("prefer", &other),
            Encrypted(false),
            None,
        ),
        (
            "localhost",
            15437,
            with("prefer", &unreadable),
            Encrypted(false),
            None,
        ),
        (
            "localhost",
            15437,
            "sslmode=require".into(),
            Refused("server does not support TLS"),
            None,
        ),
        // a wrong password is refused over both transports
        (
            "wrong",
            15433,
            "sslmode=prefer".into(),
            Refused("password authentication failed"),
            None,
        ),
    ];
    let mut wrong = Vec::new();
    for (host, port, options, said, told) in cases {
        let shown = options.replace(&dir, "TLS");
        let (answer, raised) = ask(host, port, options);
        println!("{host:<10} {port} {shown:<52} {answer:?} {raised:?}");
        let as_said = match (&said, &answer) {
            (Encrypted(want), Ok(is)) => want == is,
            (Refused(words), Err(why)) => why.contains(words),
            _ => false,
        };
        let as_told = match told {
            None => raised.is_empty(),
            Some(words) => {
                raised.len() == 1
                    && raised[0].starts_with("warning SERVER_UNVERIFIED (source): ")
                    && raised[0].contains(words)
            }
        };
        if !(as_said && as_told) {
            wrong.push(format!(
                "{host} {port} {shown}: wanted {said:?} and {told:?}, got {answer:?} and {raised:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
