//! The session's two settings of provenance (spec: Session settings,
//! The Provenance Layer, Provenance of a Value; the user's rulings of
//! 2026-12-05, D27, AS109): `session(--prov)` asks for the provenance
//! layer with every result that follows and `--prov=off` stops
//! asking, `session(--origins=n)` is the bound of the origins a value
//! keeps, a number or `all`. `session` alone answers `prov = true`
//! where the layer is asked and `origins` where a bound is set.
//!
//! A one-shot run is its own session: the statement heads the query
//! before a pipe, and the run it heads is the one that is asked.

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-prov-session-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lib.csv"),
        "title,genre,pages\nThe Iliad,epic,560\nThe Odyssey,epic,430\nCandide,novel,130\n",
    )
    .unwrap();
    let mut big = String::from("n\n");
    for i in 1..=40 {
        big.push_str(&format!("{i}\n"));
    }
    std::fs::write(dir.join("big.csv"), big).unwrap();
    dir
}

/// Standard output and standard error of a run, and whether it
/// succeeded.
fn qua(dir: &Path, args: &[&str]) -> (String, String, bool) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env_remove("QUARB_TRACK")
        .current_dir(dir)
        .arg("--reproducible")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).trim_end().to_string(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
        out.status.success(),
    )
}

fn plain(dir: &Path, args: &[&str]) -> String {
    let (out, err, ok) = qua(dir, args);
    assert!(ok, "{args:?}: {err}");
    assert_eq!(err, "", "{args:?}");
    out
}

/// Standard output of a run with the switches as written and no
/// other, which succeeds and says nothing on standard error.
fn bare(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env_remove("QUARB_TRACK")
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    assert!(out.status.success(), "{args:?}: {err}");
    assert_eq!(err, "", "{args:?}");
    String::from_utf8_lossy(&out.stdout).trim_end().to_string()
}

/// The statement at the head of a query asks for the layer of the
/// run it heads, as the switch does, and the answer is the same.
#[test]
fn the_statement_asks_for_the_layer() {
    let d = fixture("asks");
    let query = "/lib/row[..2] | %(t = ::title; n = 1)";
    let by_switch = plain(&d, &["--prov", query, "lib=lib.csv"]);
    assert_eq!(
        by_switch,
        "%(t = \"The Iliad\"; n = 1)\n\
         \x20   t  lib:/row[1]::title\n\
         \x20   n\n\
         %(t = \"The Odyssey\"; n = 1)\n\
         \x20   t  lib:/row[2]::title\n\
         \x20   n"
    );
    assert_eq!(
        plain(&d, &[&format!("session(--prov) | {query}"), "lib=lib.csv"]),
        by_switch
    );
    // beside another setting, in either order
    for head in [
        "session(--prov --precision=2)",
        "session(--precision=2 --prov)",
    ] {
        assert_eq!(
            plain(&d, &[&format!("{head} | {query}"), "lib=lib.csv"]),
            by_switch,
            "{head}"
        );
    }
    // one document for a program, as under the switch
    assert_eq!(
        plain(
            &d,
            &[
                "--json",
                &format!("session(--prov) | {query}"),
                "lib=lib.csv"
            ]
        ),
        plain(&d, &["--prov", "--json", query, "lib=lib.csv"])
    );
    // and no layer where it is not asked
    assert_eq!(
        plain(&d, &[query, "lib=lib.csv"]),
        "%(t = \"The Iliad\"; n = 1)\n%(t = \"The Odyssey\"; n = 1)"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `--prov=off` stops asking: the run it heads has no layer, under
/// the switch too, the statement being the later word.
#[test]
fn off_stops_asking() {
    let d = fixture("off");
    let query = "/row[1]::title";
    assert_eq!(
        plain(
            &d,
            &[
                "--prov",
                &format!("session(--prov=off) | {query}"),
                "lib.csv"
            ]
        ),
        "The Iliad"
    );
    assert_eq!(
        plain(&d, &["--prov", query, "lib.csv"]),
        "The Iliad\n    lib:/row[1]::title"
    );
    // nothing but `off` is taken
    let (_, err, ok) = qua(&d, &["session(--prov=on) | 1", "lib.csv"]);
    assert!(!ok);
    assert!(
        err.contains("--prov asks for the provenance layer and '--prov=off' stops asking"),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// `session` alone answers the settings as a record: `prov = true`
/// where the layer is asked and `origins` where a bound is set, and
/// neither field as a session opens.
#[test]
fn the_settings_record_says_what_is_set() {
    let d = fixture("record");
    let opening = r#"%(pretty = "off"; precision = 6; diagnostics = "warning")"#;
    assert_eq!(bare(&d, &["session", "lib.csv"]), opening);
    let record = |head: &str| {
        let out = bare(&d, &[&format!("{head} | session"), "lib.csv"]);
        // (under the layer the record has its line beneath it)
        out.lines().next().unwrap_or_default().to_string()
    };
    assert_eq!(
        record("session(--prov)"),
        r#"%(pretty = "off"; precision = 6; diagnostics = "warning"; prov = true)"#
    );
    assert_eq!(
        record("session(--origins=3)"),
        r#"%(pretty = "off"; precision = 6; diagnostics = "warning"; origins = 3)"#
    );
    assert_eq!(
        record("session(--origins=all)"),
        r#"%(pretty = "off"; precision = 6; diagnostics = "warning"; origins = "all")"#
    );
    assert_eq!(
        record("session(--prov --origins=3)"),
        r#"%(pretty = "off"; precision = 6; diagnostics = "warning"; prov = true; origins = 3)"#
    );
    assert_eq!(
        record("session(--reproducible)"),
        r#"%(pretty = "off"; precision = 6; diagnostics = "warning"; reproducible = true)"#
    );
    assert_eq!(record("session(--prov --prov=off)"), opening);
    let _ = std::fs::remove_dir_all(&d);
}

/// A switch of the invocation gives the setting of the same name as
/// the session opens, the statement sets it from there on, and the
/// record answers what stands when it is read (spec: Session
/// Settings; five settings have such a switch: the diagnostics
/// level, the seed, the layer, the bound of the origins and the
/// holding back of the instants). Until the candidate of 0.78 the
/// last three stood beside the session: `qua --prov 'session'`
/// answered the three fields a session opens with, and a statement
/// after the switch could not stop what the switch asked (lang's
/// findings of 2026-12-07).
#[test]
fn a_switch_gives_the_setting_as_the_session_opens() {
    let d = fixture("switches");
    let opening = r#"%(pretty = "off"; precision = 6; diagnostics = "warning")"#;
    let first = |args: &[&str]| {
        let out = bare(&d, args);
        out.lines().next().unwrap_or_default().to_string()
    };
    assert_eq!(
        first(&["--prov", "session"]),
        r#"%(pretty = "off"; precision = 6; diagnostics = "warning"; prov = true)"#
    );
    assert_eq!(
        first(&["--origins", "3", "session"]),
        r#"%(pretty = "off"; precision = 6; diagnostics = "warning"; origins = 3)"#
    );
    assert_eq!(
        first(&["--origins", "all", "session"]),
        r#"%(pretty = "off"; precision = 6; diagnostics = "warning"; origins = "all")"#
    );
    assert_eq!(
        first(&["--reproducible", "session"]),
        r#"%(pretty = "off"; precision = 6; diagnostics = "warning"; reproducible = true)"#
    );
    assert_eq!(
        first(&["--prov", "--origins", "3", "--reproducible", "session"]),
        r#"%(pretty = "off"; precision = 6; diagnostics = "warning"; prov = true; origins = 3; reproducible = true)"#
    );
    // the statement sets it from there on
    assert_eq!(first(&["--prov", "session(--prov=off) | session"]), opening);
    assert_eq!(
        first(&["--reproducible", "session(--reproducible=off) | session"]),
        opening
    );
    assert_eq!(
        first(&["--origins", "3", "session(--origins=5) | session"]),
        r#"%(pretty = "off"; precision = 6; diagnostics = "warning"; origins = 5)"#
    );
    assert_eq!(
        first(&[
            "--diagnostics=info",
            "session(--diagnostics=warning) | session"
        ]),
        opening
    );
    assert_eq!(
        first(&["--seed", "7", "session(--seed=9) | session"]),
        r#"%(pretty = "off"; precision = 6; diagnostics = "warning"; seed = 9)"#
    );
    // and what the setting governs follows it: the instants are given
    // again after `--reproducible=off`, and held back by the switch
    assert_eq!(
        bare(&d, &["--reproducible", "/row[1]:provenance", "lib.csv"]),
        "?lib:/row[1]"
    );
    let again = bare(
        &d,
        &[
            "--reproducible",
            "session(--reproducible=off) | /row[1]:provenance",
            "lib.csv",
        ],
    );
    assert!(again.starts_with("?lib:/row[1]@2"), "{again}");
    let _ = std::fs::remove_dir_all(&d);
}

/// The settings that stop, `--prov=off` and `--reproducible=off`,
/// are taken wherever the statement stands, and so is `--origins`:
/// after another command the statement is held to the inventory's
/// signature, which named none of the three, so `session(--prov) |
/// session(--prov=off)` was refused at the parse as an option
/// `session` has not (lang's finding of 2026-12-07). The signature
/// names them, and a refusal prints it.
#[test]
fn a_statement_after_another_takes_every_setting() {
    let d = fixture("after");
    let opening = r#"%(pretty = "off"; precision = 6; diagnostics = "warning")"#;
    let first = |query: &str| {
        let out = bare(&d, &[query]);
        out.lines().next().unwrap_or_default().to_string()
    };
    assert_eq!(
        first("session(--prov) | session(--prov=off) | session"),
        opening
    );
    assert_eq!(
        first("session(--reproducible) | session(--reproducible=off) | session"),
        opening
    );
    assert_eq!(
        first("session(--origins=3) | session(--origins=all) | session"),
        r#"%(pretty = "off"; precision = 6; diagnostics = "warning"; origins = "all")"#
    );
    let (_, err, ok) = qua(&d, &["1 | session(--nosuch)"]);
    assert!(!ok);
    assert!(
        err.contains(
            "'session' has no option '--nosuch'; the signature: session(-p|--pretty=always|structures|off? --precision=n? -d|--diagnostics=error|warning|info|debug? --seed=n? --prov[=off] --node-digest[=off] --ancestry-digest[=off] --subtree-digest[=off] --origins=n|all? --reproducible[=off])"
        ),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The settings are read from no node: under the layer the record
/// has no origin (spec: Provenance of a Value, a value computed from
/// nothing that was read has none). It answered the root's (lang's
/// finding of 2026-12-07).
#[test]
fn the_settings_record_has_no_origin() {
    let d = fixture("origin");
    let (out, err, ok) = qua(&d, &["--prov", "--json", "session"]);
    assert!(ok, "{err}");
    let document = out.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        document.contains(
            r#""provenance": [{"pretty": [], "precision": [], "diagnostics": [], "prov": [], "reproducible": []}]"#
        ),
        "{document}"
    );
    // and after a path, where the thread stands on a node
    let (out, err, ok) = qua(&d, &["--prov", "--json", "/row[1] | session", "lib.csv"]);
    assert!(ok, "{err}");
    let document = out.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        document.contains(r#""pretty": [], "precision": [], "diagnostics": []"#),
        "{document}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// The bound of the origins a value keeps, set by the statement: a
/// number or `all`, as the switch `--origins` takes it, and for the
/// run the statement heads.
#[test]
fn the_statement_sets_the_bound() {
    let d = fixture("bound");
    let line = "/big/row[..5]::n @| sum | :%provenance:text";
    let kept = "?big:/row[1]::n;\
                big:/row[2]::n;\
                big:/row[3]::n;\
                big:/row[4]::n;\
                big:/row[5]::n";
    assert_eq!(plain(&d, &[line, "big=big.csv"]), kept);
    assert_eq!(
        plain(
            &d,
            &[&format!("session(--origins=3) | {line}"), "big=big.csv"]
        ),
        "?big:/row×5"
    );
    assert_eq!(
        plain(&d, &["--origins", "3", line, "big=big.csv"]),
        "?big:/row×5"
    );
    let all = "/big/row::n @| sum | :@origin | count";
    assert_eq!(plain(&d, &[all, "big=big.csv"]), "8");
    assert_eq!(
        plain(
            &d,
            &[&format!("session(--origins=all) | {all}"), "big=big.csv"]
        ),
        "40"
    );
    // the statement is the later word beside the switch
    assert_eq!(
        plain(
            &d,
            &[
                "--origins",
                "3",
                &format!("session(--origins=all) | {all}"),
                "big=big.csv"
            ]
        ),
        "40"
    );
    // no bound of none, and no word but `all`
    for bad in ["0", "some"] {
        let (_, err, ok) = qua(
            &d,
            &[&format!("session(--origins={bad}) | 1"), "big=big.csv"],
        );
        assert!(!ok, "{bad}");
        assert!(
            err.contains("--origins takes a number from one up, or 'all'"),
            "{bad}: {err}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// A result that is one scalar read from nothing has an empty line
/// under it, and no line of the layer ends in a space.
#[test]
fn no_line_of_the_layer_ends_in_a_space() {
    let d = fixture("spaces");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .current_dir(&d)
        .args(["--reproducible", "--prov", "= 1 + 2", "lib.csv"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "3\n\n");
    let _ = std::fs::remove_dir_all(&d);
}

/// `session(--reproducible)` holds back the two rungs of a datum's
/// instant that vary with the machine and the run, the source's
/// modification time and the moment of reading, as the switch
/// `--reproducible` does (the user's ruling of 2026-12-07, AS118), and
/// `--reproducible=off` stops. `session` alone answers
/// `reproducible = true` where it is set.
#[test]
fn the_statement_holds_back_the_instants_of_the_machine() {
    let d = fixture("reproducible");
    // (run with no switch: the statement alone decides)
    let run = |query: &str| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
            .env("QUARB_LOCALE", "C")
            .env_remove("QUARB_TRACK")
            .current_dir(&d)
            .args([query, "lib=lib.csv"])
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        assert!(out.status.success(), "{query}: {err}");
        String::from_utf8_lossy(&out.stdout).trim_end().to_string()
    };
    // a file's node has its file's time as its instant
    let stamped = run("/lib/row[1]:provenance");
    assert!(stamped.starts_with("?lib:/row[1]@"), "{stamped}");
    assert_eq!(
        run("session(--reproducible) | /lib/row[1]:provenance"),
        "?lib:/row[1]"
    );
    assert_eq!(run("session(--reproducible) | /lib/row[1]:instant"), "null");
    // the layer's lines too
    assert_eq!(
        run("session(--reproducible --prov) | /lib/row[1]::title"),
        "The Iliad\n    lib:/row[1]::title"
    );
    // off again, and the record
    assert_eq!(
        run("session(--reproducible --reproducible=off) | /lib/row[1]:provenance"),
        stamped
    );
    assert_eq!(
        run("session(--reproducible) | session"),
        r#"%(pretty = "off"; precision = 6; diagnostics = "warning"; reproducible = true)"#
    );
    assert_eq!(
        run("session(--reproducible --reproducible=off) | session"),
        r#"%(pretty = "off"; precision = 6; diagnostics = "warning")"#
    );
    // nothing but `off` is taken
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .current_dir(&d)
        .args(["session(--reproducible=on) | 1", "lib=lib.csv"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("'--reproducible=off' stops; it takes nothing else"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&d);
}
/// Several settings stand in one command as every command's options
/// do, with a space between them (spec: Session settings; the user's
/// ruling of 2026-12-23 on L125: "(a)"). A `;` or a `,` between two
/// settings is refused in the sentence every command gives for it,
/// which names the fix. (It was the other way about: the settings
/// were separated by `;`, and a space was refused, "'session(…)'
/// separates its settings with ';'".) The canonical text of a query
/// writes the space.
#[test]
fn several_settings_stand_with_a_space_between_them() {
    let d = fixture("separator");
    assert_eq!(
        plain(
            &d,
            &["session(--prov --reproducible) | session", "lib=lib.csv"]
        ),
        "%(pretty = \"off\"; precision = 6; diagnostics = \"warning\"; prov = \
         true; reproducible = true)"
    );
    assert_eq!(
        plain(
            &d,
            &[
                "session(--prov --prov=off --origins=3) | session",
                "lib=lib.csv"
            ]
        ),
        "%(pretty = \"off\"; precision = 6; diagnostics = \"warning\"; \
         origins = 3; reproducible = true)"
    );
    let refused = |query: &str| {
        let (out, err, ok) = qua(&d, &[query, "lib=lib.csv"]);
        assert!(!ok, "{query}: {out}");
        assert_eq!(out, "", "{query}");
        err
    };
    assert_eq!(
        refused("session(--prov; --reproducible) | session"),
        "error SYNTAX (query): parse error: the options of 'session' are \
         separated by a space, as in the shell, and take no ';' between them: \
         'session(-opt --opt=value)' (at character 17)"
    );
    assert_eq!(
        refused("session(--prov, --reproducible) | session"),
        "error SYNTAX (query): parse error: the options of 'session' are \
         separated by a space, as in the shell, and take no ';' between them: \
         'session(-opt --opt=value)' (at character 17)"
    );
    assert_eq!(
        refused("session(--precision=2; --prov) | /lib/row[1]::title"),
        "error SYNTAX (query): parse error: the options of 'session' are \
         separated by a space, as in the shell, and take no ';' between them: \
         'session(-opt --opt=value)' (at character 24)"
    );
    // the sentence is the one every command gives
    assert_eq!(
        refused("/lib/row[1]::pages @| pretty(--precision=2; --grouping)"),
        "error SYNTAX (query): parse error: the options of 'pretty' are \
         separated by a space, as in the shell, and take no ';' between them: \
         'pretty(-opt --opt=value)' (at character 43)"
    );
    // what is no setting, after a setting, is told what a setting is
    // (the first was told of the `;`), and a `;` before the closing
    // parenthesis as it was
    assert_eq!(
        refused("session(--prov 5) | session"),
        "error SYNTAX (query): parse error: 'session(…)' takes its settings \
         as options: 'session(--pretty=always)', \
         'session(--pretty=structures)', 'session(--pretty=off)', \
         'session(--precision=n)' (at character 16)"
    );
    assert_eq!(
        refused("session(--prov;) | session"),
        "error SYNTAX (query): parse error: 'session(…)' takes its settings \
         as options: 'session(--pretty=always)', \
         'session(--pretty=structures)', 'session(--pretty=off)', \
         'session(--precision=n)' (at character 9)"
    );
    // the canonical text
    assert_eq!(
        plain(&d, &["--expand", "session(--prov --precision=2) | session"]),
        "session(--prov --precision=2) | session"
    );
    let _ = std::fs::remove_dir_all(&d);
}
