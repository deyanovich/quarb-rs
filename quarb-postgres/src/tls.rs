//! The connection, under TLS where `sslmode` asks for it.
//!
//! `sslmode` means what it means in PostgreSQL's own client (the
//! user's ruling of 2026-12-16, IM34):
//!
//! - `disable`: no TLS.
//! - `allow`: without TLS, and with it where the server takes no
//!   other connection.
//! - `prefer`, where nothing is written: TLS where the server offers
//!   it, else none.
//! - `require`: TLS or no connection.
//! - `verify-ca`: the certificate is signed by a trusted authority.
//! - `verify-full`: that, and it names the host.
//!
//! The authorities are those of the file `sslrootcert` names, else of
//! `~/.postgresql/root.crt`. Where that file exists the certificate
//! is checked against it whatever the mode, so `require` is
//! `verify-ca` there, and a file that cannot be read is refused;
//! where it does not exist the two verify modes are refused and any
//! other mode checks nothing. `sslrootcert=system` takes the
//! machine's own authorities: the mode is then `verify-full`, and a
//! weaker one beside it is refused. A connection over a Unix socket
//! is never under TLS. (Read in libpq's `initialize_SSL`,
//! `select_next_encryption_method` and `connection_failed`, and in
//! its documentation, on 2026-12-16.)
//!
//! Where a check was asked for and not made, the client goes on
//! without a word, and a warning is raised here (the user's rulings of
//! the same day, AS257 and AS258): the file `sslrootcert` names does
//! not exist, and the certificate is not checked; under `prefer` the
//! certificate failed its check or could not be checked, and the
//! connection is not encrypted. A server that offers no TLS, and a
//! handshake that fails otherwise, stay silent.
//!
//! Stricter than the client in one thing: a certificate names its
//! host by its alternative names alone, and one that has only a
//! common name does not pass `verify-full`.
//!
//! `tokio-postgres` reads `disable`, `prefer` and `require`, and hands
//! the handshake to its caller; the rest is here. The AGE adapter
//! connects by it too.

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio_postgres::config::{Host, SslMode};
use tokio_postgres::error::SqlState;
use tokio_postgres::tls::{ChannelBinding, MakeTlsConnect, TlsConnect, TlsStream};
use tokio_postgres::{Client, Config};
use tokio_rustls::rustls::client::danger::{
    HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier,
};
use tokio_rustls::rustls::client::{WebPkiServerVerifier, verify_server_name};
use tokio_rustls::rustls::crypto::CryptoProvider;
use tokio_rustls::rustls::pki_types::pem::PemObject;
use tokio_rustls::rustls::pki_types::{CertificateDer, InvalidDnsNameError, ServerName, UnixTime};
use tokio_rustls::rustls::server::ParsedCertificate;
use tokio_rustls::rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, Error as RustlsError, OtherError,
    RootCertStore, SignatureScheme,
};

/// Why there is no connection.
#[derive(Debug)]
pub enum ConnectError {
    /// The server's word, or the client's on the way to it.
    Server(tokio_postgres::Error),
    /// What the options ask for cannot be had.
    Options(String),
}

impl From<tokio_postgres::Error> for ConnectError {
    fn from(e: tokio_postgres::Error) -> Self {
        ConnectError::Server(e)
    }
}

/// A client error in words: the server's own sentence for an error it
/// sent, where the client displays "db error" and keeps the sentence
/// behind it, and a handshake's with its cause, which the client keeps
/// the same way.
pub fn sentence(e: &tokio_postgres::Error) -> String {
    if let Some(said) = e.as_db_error() {
        return said.message().to_string();
    }
    let said = e.to_string();
    match std::error::Error::source(e) {
        Some(cause) if said == HANDSHAKE => {
            let refused = cause
                .downcast_ref::<io::Error>()
                .and_then(|e| e.get_ref())
                .and_then(|e| e.downcast_ref::<RustlsError>());
            match refused {
                Some(e) => format!("{said}: {}", certificate_said(e)),
                None => format!("{said}: {cause}"),
            }
        }
        _ => said,
    }
}

/// A handshake's refusal in words. The library prints a refusal of
/// this file's own ([`named_by_common_name`]) as its debug form, and
/// the two refusals a server meets most by the names of its cases:
/// a certificate no root file's authority signed, and a self-signed
/// one that the root file does not hold.
fn certificate_said(e: &RustlsError) -> String {
    const BAD: &str = "invalid peer certificate";
    match e {
        RustlsError::InvalidCertificate(CertificateError::UnknownIssuer) => {
            format!("{BAD}: signed by none of the root certificates")
        }
        RustlsError::InvalidCertificate(CertificateError::Other(OtherError(own))) => {
            match own.to_string().as_str() {
                "CaUsedAsEndEntity" => format!(
                    "{BAD}: self-signed or an authority's own, and none of the root certificates"
                ),
                own => format!("{BAD}: {own}"),
            }
        }
        other => other.to_string(),
    }
}

/// The words of a failed handshake, as the client has them.
const HANDSHAKE: &str = "error performing TLS handshake";

/// Whether a client error is a failed handshake.
pub fn failed_handshake(e: &tokio_postgres::Error) -> bool {
    e.to_string() == HANDSHAKE
}

/// What `sslmode` asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    Disable,
    Allow,
    #[default]
    Prefer,
    Require,
    VerifyCa,
    VerifyFull,
}

impl Mode {
    fn word(self) -> &'static str {
        match self {
            Mode::Disable => "disable",
            Mode::Allow => "allow",
            Mode::Prefer => "prefer",
            Mode::Require => "require",
            Mode::VerifyCa => "verify-ca",
            Mode::VerifyFull => "verify-full",
        }
    }

    /// Whether the mode is no connection at all without an authority.
    fn verifies(self) -> bool {
        matches!(self, Mode::VerifyCa | Mode::VerifyFull)
    }
}

/// The two options of a connection string that are read here.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Options {
    mode: Mode,
    root: Option<String>,
}

impl Options {
    /// The options as written, each where it stands.
    pub fn read(mode: Option<&str>, root: Option<&str>) -> Result<Options, String> {
        let root = root.filter(|r| !r.is_empty()).map(str::to_string);
        let system = root.as_deref() == Some("system");
        let mode = match mode {
            None if system => Mode::VerifyFull,
            None => Mode::default(),
            Some("disable") => Mode::Disable,
            Some("allow") => Mode::Allow,
            Some("prefer") => Mode::Prefer,
            Some("require") => Mode::Require,
            Some("verify-ca") => Mode::VerifyCa,
            Some("verify-full") => Mode::VerifyFull,
            Some(other) => {
                return Err(format!(
                    "sslmode={other}: the modes are disable, allow, prefer, require, verify-ca \
                     and verify-full"
                ));
            }
        };
        if system && mode != Mode::VerifyFull {
            return Err(format!(
                "weak sslmode \"{}\" may not be used with sslrootcert=system (use \
                 \"verify-full\")",
                mode.word()
            ));
        }
        Ok(Options { mode, root })
    }
}

/// A connection string without the two options, and the options. Both
/// forms are read: the URL's query and the keywords, `sslmode=require`
/// among `host=…`.
pub fn split(config: &str) -> Result<(String, Options), String> {
    let (rest, taken) = take_options(config, &["sslmode", "sslrootcert"]);
    let options = Options::read(taken[0].as_deref(), taken[1].as_deref())?;
    Ok((rest, options))
}

/// A connection string without the options named `keys`, which are the
/// adapter's own and no word of the client's, and what each was given,
/// in the keys' order. In the URL's query a value is read with its
/// percent escapes; among the keywords as the client reads a value.
pub fn take_options(config: &str, keys: &[&str]) -> (String, Vec<Option<String>>) {
    let mut taken: Vec<Option<String>> = vec![None; keys.len()];
    let at = |key: &str| keys.iter().position(|k| *k == key);
    let rest = if is_url(config) {
        // (the options open after the login, as every adapter reads
        // an address: cut at the first `?` of the string, a password
        // that held one was cut in two)
        match quarb::target::address_and_options(config) {
            (_, None) => config.to_string(),
            (head, Some(query)) => {
                let mut kept = Vec::new();
                for pair in query.split('&') {
                    match pair.split_once('=').and_then(|(k, v)| Some((at(k)?, v))) {
                        Some((i, value)) => taken[i] = Some(percent_decoded(value)),
                        None => kept.push(pair),
                    }
                }
                match kept.iter().all(|pair| pair.is_empty()) {
                    true => head.to_string(),
                    false => format!("{head}?{}", kept.join("&")),
                }
            }
        }
    } else {
        let mut kept = String::new();
        let mut from = 0;
        for (key, value, span) in keywords(config) {
            if let Some(i) = at(&key) {
                kept.push_str(&config[from..span.start]);
                from = span.end;
                taken[i] = Some(value);
            }
        }
        kept.push_str(&config[from..]);
        kept.trim().to_string()
    };
    (rest, taken)
}

/// The `key = value` pairs of a keyword string, each with its place:
/// a value in single quotes or up to the next white space, a backslash
/// taking the character after it. What is written otherwise ends the
/// reading, and the client refuses it in its own words.
fn keywords(config: &str) -> Vec<(String, String, std::ops::Range<usize>)> {
    let mut pairs = Vec::new();
    let mut chars = config.char_indices().peekable();
    loop {
        while chars.next_if(|(_, c)| c.is_whitespace()).is_some() {}
        let Some(&(start, _)) = chars.peek() else {
            return pairs;
        };
        let mut key = String::new();
        while let Some((_, c)) = chars.next_if(|(_, c)| !c.is_whitespace() && *c != '=') {
            key.push(c);
        }
        while chars.next_if(|(_, c)| c.is_whitespace()).is_some() {}
        if chars.next_if(|(_, c)| *c == '=').is_none() {
            return pairs;
        }
        while chars.next_if(|(_, c)| c.is_whitespace()).is_some() {}
        let quoted = chars.next_if(|(_, c)| *c == '\'').is_some();
        let mut value = String::new();
        loop {
            match chars.peek().map(|(_, c)| *c) {
                None if quoted => return pairs,
                None => break,
                Some('\'') if quoted => {
                    chars.next();
                    break;
                }
                Some(c) if !quoted && c.is_whitespace() => break,
                Some('\\') => {
                    chars.next();
                    value.extend(chars.next().map(|(_, c)| c));
                }
                Some(c) => {
                    chars.next();
                    value.push(c);
                }
            }
        }
        let end = chars.peek().map_or(config.len(), |(at, _)| *at);
        pairs.push((key, value, start..end));
    }
}

/// Whether a connection string is in the URL form, as the client
/// tells the two forms apart.
fn is_url(config: &str) -> bool {
    config.starts_with("postgres://") || config.starts_with("postgresql://")
}

/// The client's configuration of a connection string, the adapter's
/// own options taken out of it already. The URL form is handed to
/// the client's parser with its login percent-encoded and every
/// other `@` written `%40` (`quarb::target::for_first_at_client`):
/// that parser ends the credentials at the first `@` of the string
/// wherever it stands, so an `@` in a password cut the password, and
/// an `@` in the database's name or in an option named another host.
pub fn parsed(config: &str) -> Result<Config, tokio_postgres::Error> {
    if is_url(config) {
        quarb::target::for_first_at_client(config).parse()
    } else {
        config.parse()
    }
}

/// The hosts a connection string names, as the client that connects
/// by it reads them: its own parse of what this adapter hands it
/// ([`parsed`]), the URL's `host=` and `hostaddr=` options with the
/// authority's host. A socket's directory is this machine, written
/// `localhost`. `None` for a string the client does not read, which
/// connects to nothing. The switch that keeps a run on this machine
/// asks here, so the host it judges is the host connected to.
pub fn hosts_named(config: &str) -> Option<Vec<String>> {
    let (rest, _) = take_options(config, &["schema", "sslmode", "sslrootcert"]);
    let config = parsed(&rest).ok()?;
    let mut hosts: Vec<String> = config
        .get_hosts()
        .iter()
        .map(|host| match host {
            Host::Tcp(name) => name.clone(),
            #[cfg(unix)]
            Host::Unix(_) => "localhost".to_string(),
        })
        .collect();
    hosts.extend(config.get_hostaddrs().iter().map(|addr| addr.to_string()));
    Some(hosts)
}

/// `%2F` read as the byte it writes; anything else as it stands.
pub fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = (bytes[at] == b'%')
            .then(|| text.get(at + 1..at + 3))
            .flatten()
            .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Connect by a connection string, its `sslmode` and `sslrootcert`
/// read here. The connection's driver is a task of the runtime in
/// progress.
pub async fn connect_by(config: &str) -> Result<Client, ConnectError> {
    let (rest, options) = split(config).map_err(ConnectError::Options)?;
    connect(&parsed(&rest)?, &options).await
}

/// Connect under `options`.
pub async fn connect(config: &Config, options: &Options) -> Result<Client, ConnectError> {
    let under_tls = |config: &Config, mode: SslMode| {
        let mut config = config.clone();
        config.ssl_mode(mode);
        config
    };
    // (the client asks for no TLS over a socket of the machine, and a
    // server offers none there)
    #[cfg(unix)]
    let local = !config.get_hosts().is_empty()
        && config
            .get_hosts()
            .iter()
            .all(|host| matches!(host, Host::Unix(_)));
    #[cfg(not(unix))]
    let local = false;
    // The authorities are read for a connection under TLS and no
    // other, as the client reads them. Under `prefer` a file that
    // cannot be read fails the handshake and not the connection, so
    // that a server with no TLS is met as it is.
    let secured = async |mode: SslMode| -> Result<Client, ConnectError> {
        let connector = match Connector::new(options) {
            Err(why) if options.mode == Mode::Prefer => Connector::refusing(why),
            made => made.map_err(ConnectError::Options)?,
        };
        let shaken = connector.shaken.clone();
        let client = open(&under_tls(config, mode), connector).await?;
        if shaken.load(Ordering::Relaxed)
            && let Some(missing) = named_and_missing(options)
        {
            tell(
                &format!("the certificate of {} is not checked: ", server_of(config)),
                &format!(
                    "the root certificate file \"{missing}\" does not exist, and sslmode={} goes on \
                     without it; the connection is encrypted",
                    options.mode.word()
                ),
            );
        }
        Ok(client)
    };
    let unsecured = async || -> Result<Client, ConnectError> {
        Ok(open(&under_tls(config, SslMode::Disable), tokio_postgres::NoTls).await?)
    };
    if local {
        return unsecured().await;
    }
    // Where the mode takes either transport and the first fails by
    // it, the other is met; the first error is the one told.
    let either = |first: Result<Client, ConnectError>| match first {
        Err(ConnectError::Server(e)) if !tells_of_the_transport(&e) => {
            Err(Err(ConnectError::Server(e)))
        }
        Err(e) => Err(Ok(e)),
        Ok(client) => Ok(client),
    };
    match options.mode {
        Mode::Disable => unsecured().await,
        Mode::Allow => match either(unsecured().await) {
            Ok(client) => Ok(client),
            Err(Err(told)) => Err(told),
            Err(Ok(first)) => secured(SslMode::Require).await.map_err(|_| first),
        },
        Mode::Prefer => match either(secured(SslMode::Prefer).await) {
            Ok(client) => Ok(client),
            Err(Err(told)) => Err(told),
            Err(Ok(first)) => match unsecured().await {
                Err(_) => Err(first),
                Ok(client) => {
                    if let Some(why) = certificate_refused(&first) {
                        tell(
                            &format!("the connection to {} is not encrypted: ", server_of(config)),
                            &format!(
                                "{why}, and sslmode=prefer goes on without TLS; sslmode=require \
                                 or a stronger mode refuses the connection there"
                            ),
                        );
                    }
                    Ok(client)
                }
            },
        },
        Mode::Require | Mode::VerifyCa | Mode::VerifyFull => secured(SslMode::Require).await,
    }
}

/// The server of a connection, in a warning's words.
fn server_of(config: &Config) -> String {
    let named = config.get_hosts().iter().find_map(|host| match host {
        Host::Tcp(name) => Some(name.clone()),
        #[cfg(unix)]
        Host::Unix(_) => None,
    });
    named
        .or_else(|| config.get_hostaddrs().first().map(|at| at.to_string()))
        .unwrap_or_else(|| "the server".to_string())
}

/// A check that was asked for and not made is told, where the client
/// goes on without a word (the user's rulings of 2026-12-16, AS257 and
/// AS258). Once for a server: a run may connect to it twice.
fn tell(head: &str, rest: &str) {
    quarb::warn_once_from_source(quarb::diagnostic::SERVER_UNVERIFIED, "source", head, rest);
}

/// The root file `sslrootcert` names, where there is none (AS257). The
/// file of the home directory is named by nobody.
fn named_and_missing(options: &Options) -> Option<&str> {
    options
        .root
        .as_deref()
        .filter(|root| *root != "system" && std::fs::metadata(root).is_err())
}

/// Why a connection under TLS failed, where it was the certificate:
/// it failed its check, or could not be checked (AS258). `None` for
/// any other failure of the handshake, which stays the client's to
/// pass over.
fn certificate_refused(first: &ConnectError) -> Option<String> {
    let ConnectError::Server(e) = first else {
        return None;
    };
    let cause = std::error::Error::source(e)?
        .downcast_ref::<io::Error>()?
        .get_ref()?;
    if let Some(Uncheckable(why)) = cause.downcast_ref() {
        return Some(format!("its certificate could not be checked ({why})"));
    }
    match cause.downcast_ref::<RustlsError>()? {
        e @ RustlsError::InvalidCertificate(_) => Some(format!(
            "its certificate failed the check ({})",
            certificate_said(e)
        )),
        _ => None,
    }
}

/// The authorities could not be read, so no certificate can be
/// checked.
#[derive(Debug)]
struct Uncheckable(String);

impl std::fmt::Display for Uncheckable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Uncheckable {}

async fn open<T>(config: &Config, tls: T) -> Result<Client, tokio_postgres::Error>
where
    T: MakeTlsConnect<tokio_postgres::Socket>,
    T::Stream: Send + 'static,
    T::TlsConnect: Send,
    <T::TlsConnect as TlsConnect<tokio_postgres::Socket>>::Future: Send,
{
    let (client, connection) = config.connect(tls).await?;
    tokio::spawn(connection);
    Ok(client)
}

/// Whether the connection failed in a way the client meets over the
/// other transport (libpq's `connection_failed`): the handshake, or
/// the server's refusal while it authenticates, its `pg_hba.conf`
/// having an entry for each transport. The client goes on after any
/// refusal of that moment; only these two can fall out otherwise
/// there. A server that is not there, a failure on the client's own
/// side (no password given) and what is refused after the
/// authentication (no such database) are told at once.
fn tells_of_the_transport(e: &tokio_postgres::Error) -> bool {
    match e.code() {
        Some(code) => {
            *code == SqlState::INVALID_AUTHORIZATION_SPECIFICATION
                || *code == SqlState::INVALID_PASSWORD
        }
        None => {
            let said = e.to_string();
            [
                HANDSHAKE,
                "error communicating with the server",
                "connection closed",
            ]
            .contains(&said.as_str())
        }
    }
}

/// The handshake, as `tokio-postgres` asks its caller for it.
struct Connector {
    /// The handshake's terms, or why there can be none.
    terms: Result<Arc<ClientConfig>, String>,
    /// Whether a handshake was done: under `prefer` a server may have
    /// offered none.
    shaken: Arc<AtomicBool>,
}

impl Connector {
    /// A connector whose handshake fails, saying `why`.
    fn refusing(why: String) -> Connector {
        Connector {
            terms: Err(why),
            shaken: Arc::default(),
        }
    }

    fn new(options: &Options) -> Result<Connector, String> {
        let provider = Arc::new(tokio_rustls::rustls::crypto::ring::default_provider());
        let verifier: Arc<dyn ServerCertVerifier> = match authorities(options)? {
            None => Arc::new(Unchecked(provider.clone())),
            Some(own) => {
                let mut roots = RootCertStore::empty();
                roots.add_parsable_certificates(own.iter().cloned());
                let chain =
                    WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
                        .build()
                        .map_err(|e| format!("sslrootcert: {e}"))?;
                Arc::new(Checked {
                    chain,
                    own,
                    names: options.mode == Mode::VerifyFull,
                })
            }
        };
        let mut config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| format!("tls: {e}"))?
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_no_client_auth();
        // (what a server of `sslnegotiation=direct` asks for; the
        // others pass over it)
        config.alpn_protocols = vec![b"postgresql".to_vec()];
        Ok(Connector {
            terms: Ok(Arc::new(config)),
            shaken: Arc::default(),
        })
    }
}

/// The authorities a certificate is checked against, `None` where it
/// is not checked.
fn authorities(options: &Options) -> Result<Option<Vec<CertificateDer<'static>>>, String> {
    if options.root.as_deref() == Some("system") {
        let own = rustls_native_certs::load_native_certs().certs;
        return match own.is_empty() {
            true => Err("could not load system root certificates".to_string()),
            false => Ok(Some(own)),
        };
    }
    let file = match &options.root {
        Some(file) => std::path::PathBuf::from(file),
        None => {
            let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
            std::path::PathBuf::from(home.unwrap_or_default())
                .join(".postgresql")
                .join("root.crt")
        }
    };
    if std::fs::metadata(&file).is_err() {
        return match options.mode.verifies() {
            true => Err(format!(
                "root certificate file \"{}\" does not exist, and sslmode={} checks the \
                 server's certificate: name a file with sslrootcert=FILE, or use the machine's \
                 own authorities with sslrootcert=system",
                file.display(),
                options.mode.word()
            )),
            false => Ok(None),
        };
    }
    let told = |why: String| {
        format!(
            "could not read root certificate file \"{}\": {why}",
            file.display()
        )
    };
    let own = CertificateDer::pem_file_iter(&file)
        .and_then(|read| read.collect::<Result<Vec<_>, _>>())
        .map_err(|e| told(e.to_string()))?;
    match own.is_empty() {
        true => Err(told("it holds no certificate".to_string())),
        false => Ok(Some(own)),
    }
}

/// No authority is at hand: the server proves that it holds the key
/// of the certificate it shows, and the certificate is not checked.
#[derive(Debug)]
struct Unchecked(Arc<CryptoProvider>);

impl ServerCertVerifier for Unchecked {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, RustlsError> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        tokio_rustls::rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        tokio_rustls::rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// The certificate is checked against the authorities, and its name
/// where the mode asks for that (`names`).
#[derive(Debug)]
struct Checked {
    chain: Arc<WebPkiServerVerifier>,
    /// The authorities as they were read: a server may show one of
    /// them itself, the certificate it signed for itself handed to
    /// its clients as their root file, which is how PostgreSQL's
    /// documentation begins. The client takes it, and the library
    /// refuses an authority's certificate as a server's.
    own: Vec<CertificateDer<'static>>,
    names: bool,
}

impl ServerCertVerifier for Checked {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, RustlsError> {
        if self
            .own
            .iter()
            .any(|own| own.as_ref() == end_entity.as_ref())
        {
            let refused = |why| Err(RustlsError::InvalidCertificate(why));
            match validity(end_entity.as_ref()) {
                None => return refused(CertificateError::BadEncoding),
                Some((from, _)) if now.as_secs() < from => {
                    return refused(CertificateError::NotValidYet);
                }
                Some((_, until)) if now.as_secs() > until => {
                    return refused(CertificateError::Expired);
                }
                Some(_) => {}
            }
            if self.names {
                verify_server_name(&ParsedCertificate::try_from(end_entity)?, server_name)
                    .map_err(|e| named_by_common_name(e, end_entity))?;
            }
            return Ok(ServerCertVerified::assertion());
        }
        // (the library checks the chain first and the name last, so
        // the name's refusal says that the chain held)
        match self.chain.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        ) {
            Err(RustlsError::InvalidCertificate(
                CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
            )) if !self.names => Ok(ServerCertVerified::assertion()),
            other => other.map_err(|e| named_by_common_name(e, end_entity)),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        self.chain.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        self.chain.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.chain.supported_verify_schemes()
    }
}

/// The refusal of a name, where the certificate gives no alternative
/// name and has a common name: PostgreSQL's client reads that one, the
/// library does not, and its words would not say which of the two
/// names is missing.
fn named_by_common_name(e: RustlsError, certificate: &CertificateDer<'_>) -> RustlsError {
    match &e {
        RustlsError::InvalidCertificate(CertificateError::NotValidForNameContext {
            presented,
            ..
        }) if presented.is_empty() => match common_name(certificate.as_ref()) {
            Some(name) => RustlsError::InvalidCertificate(CertificateError::Other(OtherError(
                Arc::new(io::Error::other(format!(
                    "the certificate gives its host only as a common name, \"{name}\", which is \
                     not read: sslmode=verify-full takes the alternative names (subjectAltName)"
                ))),
            ))),
            None => e,
        },
        _ => e,
    }
}

/// The common name of a certificate's subject: the text after the
/// attribute's identifier, 2.5.4.3.
fn common_name(certificate: &[u8]) -> Option<String> {
    const COMMON_NAME: [u8; 5] = [0x06, 0x03, 0x55, 0x04, 0x03];
    let (_, _, after_dates) = element(dates_on(certificate)?)?;
    let (_, subject, _) = element(after_dates)?;
    let at = subject
        .windows(COMMON_NAME.len())
        .position(|window| window == COMMON_NAME)?;
    let (_, name, _) = element(&subject[at + COMMON_NAME.len()..])?;
    Some(String::from_utf8_lossy(name).into_owned())
}

/// One element of DER: its tag, its content, what follows it.
fn element(der: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = der.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (length, rest) = match first {
        0..=0x7f => (usize::from(first), rest),
        0x81..=0x84 => {
            let (written, rest) = rest.split_at_checked(usize::from(first & 0x7f))?;
            let length = written
                .iter()
                .fold(0usize, |length, byte| length << 8 | usize::from(*byte));
            (length, rest)
        }
        _ => return None,
    };
    let (content, rest) = rest.split_at_checked(length)?;
    Some((tag, content, rest))
}

/// A certificate's DER from the dates on: the fifth member of what is
/// signed, after the version, the serial number, the signature's
/// algorithm and the issuer. The subject follows them.
fn dates_on(certificate: &[u8]) -> Option<&[u8]> {
    let (_, whole, _) = element(certificate)?;
    let (_, mut signed, _) = element(whole)?;
    if signed.first() == Some(&0xa0) {
        signed = element(signed)?.2;
    }
    for _ in 0..3 {
        signed = element(signed)?.2;
    }
    Some(signed)
}

/// The seconds between which a certificate holds.
fn validity(certificate: &[u8]) -> Option<(u64, u64)> {
    // `YYMMDDhhmmssZ`, the years 1950 to 2049, or `YYYYMMDDhhmmssZ`
    fn seconds(tag: u8, text: &[u8]) -> Option<u64> {
        let text = std::str::from_utf8(text).ok()?.strip_suffix('Z')?;
        let (year, rest) = match tag {
            0x17 => {
                let (year, rest) = text.split_at_checked(2)?;
                let year: i64 = year.parse().ok()?;
                (year + if year < 50 { 2000 } else { 1900 }, rest)
            }
            0x18 => {
                let (year, rest) = text.split_at_checked(4)?;
                (year.parse().ok()?, rest)
            }
            _ => return None,
        };
        if rest.len() != 10 {
            return None;
        }
        let part = |at: usize| rest.get(at..at + 2)?.parse::<i64>().ok();
        let (month, day) = (part(0)?, part(2)?);
        // the days since 1970 of a Gregorian date, the year from March
        let y = if month <= 2 { year - 1 } else { year };
        let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
        let days = 365 * y + y / 4 - y / 100 + y / 400 + of_year - 719_468;
        let within = part(4)? * 3600 + part(6)? * 60 + part(8)?;
        // (a date before 1970 holds from the start)
        Some(u64::try_from(days * 86_400 + within).unwrap_or(0))
    }
    let (_, dates, _) = element(dates_on(certificate)?)?;
    let (tag, from, rest) = element(dates)?;
    let from = seconds(tag, from)?;
    let (tag, until, _) = element(rest)?;
    Some((from, seconds(tag, until)?))
}

/// One handshake with one host.
struct Handshake {
    terms: Result<Arc<ClientConfig>, String>,
    shaken: Arc<AtomicBool>,
    name: ServerName<'static>,
}

impl<S> MakeTlsConnect<S> for Connector
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    type Stream = Secured<S>;
    type TlsConnect = Handshake;
    type Error = InvalidDnsNameError;

    fn make_tls_connect(&mut self, domain: &str) -> Result<Handshake, InvalidDnsNameError> {
        Ok(Handshake {
            terms: self.terms.clone(),
            shaken: self.shaken.clone(),
            name: ServerName::try_from(domain.to_string())?,
        })
    }
}

impl<S> TlsConnect<S> for Handshake
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    type Stream = Secured<S>;
    type Error = io::Error;
    type Future = Pin<Box<dyn Future<Output = io::Result<Secured<S>>> + Send>>;

    fn connect(self, stream: S) -> Self::Future {
        Box::pin(async move {
            let terms = self
                .terms
                .map_err(|why| io::Error::other(Uncheckable(why)))?;
            let stream = tokio_rustls::TlsConnector::from(terms)
                .connect(self.name, stream)
                .await?;
            self.shaken.store(true, Ordering::Relaxed);
            Ok(Secured(Box::new(stream)))
        })
    }
}

/// The stream under TLS.
struct Secured<S>(Box<tokio_rustls::client::TlsStream<S>>);

impl<S: AsyncRead + AsyncWrite + Unpin> TlsStream for Secured<S> {
    /// None is offered: the password's exchange is SCRAM without it.
    fn channel_binding(&self) -> ChannelBinding {
        ChannelBinding::none()
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncRead for Secured<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncWrite for Secured<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(config: &str) -> (String, Mode, Option<String>) {
        let (rest, options) = split(config).unwrap();
        (rest, options.mode, options.root)
    }

    #[test]
    fn the_two_options_are_taken_out_of_both_forms() {
        for (config, rest, mode, root) in [
            (
                "postgres://reader@db.example/library",
                "postgres://reader@db.example/library",
                Mode::Prefer,
                None,
            ),
            (
                "postgres://reader@db.example/library?sslmode=require",
                "postgres://reader@db.example/library",
                Mode::Require,
                None,
            ),
            (
                "postgresql://db.example/library?connect_timeout=5&sslmode=verify-full\
                 &sslrootcert=%2Fetc%2Fca.pem&application_name=qua",
                "postgresql://db.example/library?connect_timeout=5&application_name=qua",
                Mode::VerifyFull,
                Some("/etc/ca.pem"),
            ),
            (
                "host=db.example sslmode = 'verify-ca' sslrootcert='my ca.pem' dbname=library",
                "host=db.example  dbname=library",
                Mode::VerifyCa,
                Some("my ca.pem"),
            ),
            (
                "host=/run/postgresql dbname=library sslmode=disable",
                "host=/run/postgresql dbname=library",
                Mode::Disable,
                None,
            ),
            // (a value that only looks like the option)
            (
                r"host=db.example password='a sslmode=require \' b'",
                r"host=db.example password='a sslmode=require \' b'",
                Mode::Prefer,
                None,
            ),
        ] {
            let said = read(config);
            assert_eq!(said.1, mode, "{config}");
            assert_eq!(said.2.as_deref(), root, "{config}");
            assert_eq!(
                said.0.split_whitespace().collect::<Vec<_>>(),
                rest.split_whitespace().collect::<Vec<_>>(),
                "{config}"
            );
            // what is left is the client's to read
            said.0.parse::<Config>().unwrap();
        }
    }

    /// The hosts of a connection string are the ones the client
    /// connects to: an `@` after the host is no login's, and the
    /// URL's `host=` and `hostaddr=` options are hosts.
    #[test]
    fn the_hosts_a_connection_string_names() {
        for (config, hosts) in [
            ("postgres://db.example/library", vec!["db.example"]),
            (
                "postgres://ada:pw@db.example:5433/library",
                vec!["db.example"],
            ),
            // an `@` in an option or in the database's name
            (
                "postgres://localhost/app?application_name=a@db.example/x",
                vec!["localhost"],
            ),
            ("postgres://localhost/notes@db.example", vec!["localhost"]),
            // a password that holds what would end it
            ("postgres://ada:Zq@Zk@localhost/app", vec!["localhost"]),
            ("postgres://ada:Zq/Zk@localhost/app", vec!["localhost"]),
            ("postgres://ada:Zq?Zk@localhost/app", vec!["localhost"]),
            // the options that name a host
            (
                "postgres://localhost/app?host=db.example",
                vec!["localhost", "db.example"],
            ),
            (
                "postgres://localhost/app?hostaddr=192.0.2.7",
                vec!["localhost", "192.0.2.7"],
            ),
            (
                "postgres://localhost/app?%68ost=db.example&schema=archive",
                vec!["localhost", "db.example"],
            ),
            ("postgres:///app?host=/run/postgresql", vec!["localhost"]),
            ("postgresql://[::1]:5432/app", vec!["::1"]),
            // the keywords
            ("host=db.example dbname=app", vec!["db.example"]),
            ("host=/run/postgresql dbname=app", vec!["localhost"]),
            (
                "host=localhost hostaddr=192.0.2.7 dbname=app",
                vec!["localhost", "192.0.2.7"],
            ),
        ] {
            let hosts: Vec<String> = hosts.iter().map(|h| h.to_string()).collect();
            assert_eq!(hosts_named(config), Some(hosts), "{config}");
        }
        // a password is the login's whole
        let read = parsed("postgres://ada:Zq@Zk@localhost/app").unwrap();
        assert_eq!(read.get_user(), Some("ada"));
        assert_eq!(read.get_password(), Some(&b"Zq@Zk"[..]));
        let (rest, taken) = take_options(
            "postgres://ada:Zq?Zk@localhost/app?schema=archive",
            &["schema"],
        );
        assert_eq!(rest, "postgres://ada:Zq?Zk@localhost/app");
        assert_eq!(taken, [Some("archive".to_string())]);
    }

    #[test]
    fn the_modes_and_the_machines_own_authorities() {
        let at = |options: &str| format!("postgres://db.example/library?{options}");
        assert_eq!(
            split(&at("sslmode=verify")).unwrap_err(),
            "sslmode=verify: the modes are disable, allow, prefer, require, verify-ca and \
             verify-full"
        );
        // the default moves with `system`, and no weaker mode stands
        // beside it
        assert_eq!(read(&at("sslrootcert=system")).1, Mode::VerifyFull);
        assert_eq!(
            split(&at("sslmode=require&sslrootcert=system")).unwrap_err(),
            "weak sslmode \"require\" may not be used with sslrootcert=system (use \
             \"verify-full\")"
        );
        assert_eq!(
            read(&at("sslmode=require&sslrootcert=ca.pem")),
            (
                "postgres://db.example/library".to_string(),
                Mode::Require,
                Some("ca.pem".to_string())
            )
        );
    }

    /// What libpq does with the root file: one that exists is read
    /// whatever the mode, one that does not is the verify modes' to
    /// refuse.
    #[test]
    fn a_root_file_is_read_where_it_exists() {
        let dir = std::env::temp_dir().join(format!("quarb-pg-tls-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("ca.pem");
        std::fs::write(&file, "Sing, goddess\n").unwrap();
        let read = |mode: &str, root: &std::path::Path| {
            authorities(&Options::read(Some(mode), Some(&root.display().to_string())).unwrap())
        };
        for mode in ["allow", "prefer", "require", "verify-ca", "verify-full"] {
            assert_eq!(
                read(mode, &file).unwrap_err(),
                format!(
                    "could not read root certificate file \"{}\": it holds no certificate",
                    file.display()
                ),
                "{mode}"
            );
        }
        let missing = dir.join("missing.pem");
        for mode in ["allow", "prefer", "require"] {
            assert_eq!(read(mode, &missing), Ok(None), "{mode}");
        }
        for mode in ["verify-ca", "verify-full"] {
            let e = read(mode, &missing).unwrap_err();
            assert!(e.contains("missing.pem\" does not exist"), "{mode}: {e}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The dates and the common name of a certificate's DER, over one
    /// made by hand.
    #[test]
    fn a_certificates_dates_and_common_name_are_read() {
        let element = |tag: u8, content: &[u8]| {
            let mut out = vec![tag];
            match content.len() {
                n @ 0..=0x7f => out.push(n as u8),
                n => out.extend([0x82, (n >> 8) as u8, n as u8]),
            }
            out.extend(content);
            out
        };
        let dates = [
            element(0x17, b"700101000000Z"),
            element(0x18, b"20501216233000Z"),
        ]
        .concat();
        let signed = [
            element(0xa0, &element(0x02, &[2])),
            element(0x02, &[7]),
            element(0x30, &[0; 9]),
            element(0x30, &[0; 200]),
            element(0x30, &dates),
            element(
                0x30,
                &element(
                    0x31,
                    &element(
                        0x30,
                        &[element(0x06, &[0x55, 4, 3]), element(0x0c, b"db.example")].concat(),
                    ),
                ),
            ),
        ]
        .concat();
        let whole = element(0x30, &element(0x30, &signed));
        assert_eq!(validity(&whole), Some((0, 2_554_846_200)));
        assert_eq!(validity(&whole[..40]), None);
        let certificate = CertificateDer::from(whole);
        assert_eq!(common_name(&certificate).as_deref(), Some("db.example"));
        let refused = |presented: &[&str]| {
            certificate_said(&named_by_common_name(
                RustlsError::InvalidCertificate(CertificateError::NotValidForNameContext {
                    expected: ServerName::try_from("db.example").unwrap(),
                    presented: presented.iter().map(|name| name.to_string()).collect(),
                }),
                &certificate,
            ))
        };
        assert_eq!(
            refused(&[]),
            "invalid peer certificate: the certificate gives its host only as a common name, \
             \"db.example\", which is not read: sslmode=verify-full takes the alternative names \
             (subjectAltName)"
        );
        // (another host's names are the library's to tell)
        assert!(!refused(&["other.example"]).contains("common name"));
    }
}
