//! A target that carries a user and a password is not printed back
//! as written (lang's finding S26 of 2026-12-04, on the released
//! 0.77.0; the user's word: it is mended in 0.78, with no release
//! between). The errors that quote a mount's target mask the
//! password, in a URL and in the keyword form of a PostgreSQL
//! connection, and the kaiv export's header declares a store without
//! its userinfo and its options (held by the export's unit test,
//! `the_exports_header_declares_sources_without_credentials`, and by
//! `quarb::target_source`'s own).

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-secrets-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("shelf.json"), r#"{"books": [{"title": "Faust"}]}"#).unwrap();
    dir
}

/// `qua` over a query and the mount strings given: standard output
/// and standard error, each trimmed, and whether the run succeeded.
fn qua_over(dir: &Path, query: &str, mounts: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(dir)
        .args(["--reproducible", query])
        .args(mounts)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

/// An error quotes a target with its password masked.
#[test]
fn a_target_with_credentials_is_not_printed_back() {
    let d = fixture("secrets");
    // a name taken, the second source a PostgreSQL keyword target
    let (_, err, ok) = qua_over(
        &d,
        "/s",
        &[
            "s=shelf.json",
            "s=host=db user=ada password=s3cret dbname=app",
        ],
    );
    assert!(!ok);
    assert!(err.contains("password=***"), "{err}");
    assert!(!err.contains("s3cret"), "{err}");
    // a mount string refused, whose remedy writes the target again
    let (_, err, ok) = qua_over(&d, "/s", &["s=json:neo4j://ada:s3cret@localhost/neo4j"]);
    assert!(!ok);
    assert!(err.contains("neo4j://ada:***@localhost/neo4j"), "{err}");
    assert!(!err.contains("s3cret"), "{err}");
    let _ = std::fs::remove_dir_all(&d);
}

/// The made-up secret that every mount string below carries, and
/// the two characters a password is made to open with where it
/// holds a mark of an address. Neither is in anything `qua` prints.
const S: &str = "MadeUp7x";
const HEAD: &str = "Zq";

/// `qua` over `args`, held to twenty seconds: what it printed, on
/// both streams together, and whether the run succeeded.
fn told(dir: &Path, offline: &str, args: &[String]) -> (String, bool) {
    use std::io::Read;
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("NO_COLOR", "1")
        .env("QUARB_OFFLINE", offline)
        .current_dir(dir)
        .arg("--reproducible")
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > std::time::Duration::from_secs(20) {
            let _ = child.kill();
            panic!("no answer in twenty seconds: {args:?}");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let mut said = String::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut said)
        .unwrap();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut said)
        .unwrap();
    (said, status.success())
}

/// Every form a mount string carries a secret in.
fn secret_bearing() -> Vec<(String, bool)> {
    // (the mount string, whether opening it alone is quick on a
    // machine where nothing listens: a driver that waits out a
    // selection of servers is asked only where it is refused first)
    let mut forms = vec![
        (format!("neo4j://virgil:{S}@127.0.0.1:1/db"), true),
        (format!("postgres://virgil:{S}@127.0.0.1:1/db"), true),
        (format!("mssql://sa:{S}@127.0.0.1:1/db"), true),
        (format!("imaps://virgil:{S}@127.0.0.1:1/INBOX"), true),
        (format!("mongodb://virgil:{S}@127.0.0.1:1/"), false),
        (format!("http://virgil:{S}@127.0.0.1:1/x.json"), true),
        (format!("web:http://virgil:{S}@127.0.0.1:1/x.html"), true),
        (
            format!("host=127.0.0.1 port=1 user=virgil password={S} dbname=x"),
            true,
        ),
        (
            format!("host=127.0.0.1 port=1 user=virgil password='{HEAD} {S}' dbname=x"),
            true,
        ),
        (
            format!("az://acct/shelf?sas=sig={S}&endpoint=http://127.0.0.1:1"),
            true,
        ),
        (format!("firebase://127.0.0.1:1?auth={S}"), true),
        (format!("azz://127.0.0.1:1/c?sig={S}"), true),
        // an option a file does not take, a secret's and one whose
        // name no pattern knows for a secret's
        (format!("shelf.json?password={S}"), true),
        (format!("shelf.json?token={S}"), true),
        (format!("shelf.json?kee={S}"), true),
        (format!("text:shelf.json?sas={S}"), true),
    ];
    // a password that holds a mark of an address, written raw
    for mark in ['#', '/', '?', '@', ':'] {
        forms.push((
            format!("neo4j://virgil:{HEAD}{mark}{S}@127.0.0.1:1/db"),
            true,
        ));
        forms.push((format!("mssql://sa:{HEAD}{mark}{S}@127.0.0.1:1/db"), true));
    }
    forms
}

/// No refusal of a mount string prints what is secret in it: every
/// form that carries a secret, each way `qua` comes to quote it.
/// (The review of 2026-12-17 found eight texts of the released
/// 0.79.0 that printed a password, and four shapes of one that the
/// mask let pass. Each text had to remember the mask. Now an error
/// and a diagnostic pass through it where they are made, and the
/// host passes what it prints through it once more.)
#[test]
fn no_refusal_prints_a_secret() {
    let d = fixture("matrix");
    std::fs::write(d.join("apex.model"), "mount shelf.json;\n").unwrap();
    let mut asked = 0;
    for (form, quick) in secret_bearing() {
        // each way a mount string comes to be quoted
        let mut ways: Vec<(&str, Vec<String>)> = vec![
            // under a name no bare step spells
            ("1", vec!["/x".into(), format!("a--b={form}")]),
            // under a name the root holds already
            (
                "1",
                vec!["/x".into(), "s=shelf.json".into(), format!("s={form}")],
            ),
            // beside a model's apex mount
            (
                "1",
                vec![
                    "--model".into(),
                    "apex.model".into(),
                    "/x".into(),
                    form.clone(),
                ],
            ),
            // under a word that is no reading
            ("1", vec!["/x".into(), format!("nosuchreading:{form}")]),
            // refused where it is mounted, nothing reached
            ("1", vec!["/x".into(), form.clone()]),
            ("1", vec!["/x".into(), format!("db={form}")]),
        ];
        if quick {
            // opened, on a machine where nothing listens
            ways.push(("localhost", vec!["/x".into(), form.clone()]));
            ways.push((
                "localhost",
                vec!["/x".into(), format!("db={form}"), "s=shelf.json".into()],
            ));
        }
        // in a model's own statement: alone, under a name no step
        // spells, twice under one name, and beside another source
        for (file, text) in [
            ("alone.model", format!("mount {form};\n")),
            ("name.model", format!("mount a--b={form};\n")),
            ("twice.model", format!("mount s={form};\nmount s={form};\n")),
            ("beside.model", format!("mount {form} s=shelf.json;\n")),
            ("old.model", format!("mount db: {form};\n")),
        ] {
            // (a model's statement ends at `;` and a mount string at
            // white space: the keyword form is one string in quotes
            // nowhere, so it is left to the command line's ways)
            if form.contains(' ') {
                continue;
            }
            std::fs::write(d.join(file), text).unwrap();
            ways.push(("1", vec!["--model".into(), file.into(), "/x".into()]));
            if file == "alone.model" {
                ways.push((
                    "1",
                    vec![
                        "--model".into(),
                        file.into(),
                        "/x".into(),
                        "shelf.json".into(),
                    ],
                ));
            }
        }
        for (offline, args) in ways {
            let (said, _) = told(&d, offline, &args);
            asked += 1;
            assert!(
                !said.contains(S),
                "the secret is printed\n  qua {args:?}\n  QUARB_OFFLINE={offline}\n{said}"
            );
            // (nothing of a password that holds a mark, either)
            if form.contains(HEAD) {
                assert!(
                    !said.contains(HEAD),
                    "the head of the password is printed\n  qua {args:?}\n{said}"
                );
            }
        }
    }
    // (the count, so that a matrix cut short is seen)
    assert!(asked > 300, "{asked} runs");
    let _ = std::fs::remove_dir_all(&d);
}
