//! Resident sessions: a session answers the queries it was started
//! for — its sources from its directory, in its output form — and
//! another client with another form or directory gets a session of
//! its own.

#![cfg(unix)]

use std::path::{Path, PathBuf};

fn fixture(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarb-resident-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for sub in ["a", "b"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
        std::fs::write(dir.join(sub).join("t.txt"), format!("in {sub}\n")).unwrap();
    }
    std::fs::write(dir.join("a/f.json"), r#"{"n": 7}"#).unwrap();
    dir
}

fn qua(cwd: &Path, args: &[&str]) -> String {
    let runtime = std::env::temp_dir().join(format!("quarb-resident-run-{}", std::process::id()));
    std::fs::create_dir_all(&runtime).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("XDG_RUNTIME_DIR", &runtime)
        .current_dir(cwd)
        .args(["--resident", "--resident-ttl", "2"])
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

#[test]
fn a_session_is_keyed_by_its_output_form_and_directory() {
    let dir = fixture("key");
    // a --json session, then a plain client for the same source
    assert_eq!(qua(&dir.join("a"), &["--json", "/n::", "f.json"]), "[7]");
    assert_eq!(qua(&dir.join("a"), &["/n::", "f.json"]), "7");
    assert_eq!(qua(&dir.join("a"), &["--json", "/n::", "f.json"]), "[7]");
    // the same relative source from two directories
    assert_eq!(qua(&dir.join("a"), &["/paragraph::", "text:t.txt"]), "in a");
    assert_eq!(qua(&dir.join("b"), &["/paragraph::", "text:t.txt"]), "in b");
}

/// The answer and what was said on standard error, under a session
/// that lives `ttl` idle seconds.
fn qua_said(cwd: &Path, ttl: &str, args: &[&str]) -> (String, String) {
    let runtime = std::env::temp_dir().join(format!("quarb-resident-run-{}", std::process::id()));
    std::fs::create_dir_all(&runtime).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("XDG_RUNTIME_DIR", &runtime)
        .current_dir(cwd)
        .args(["--resident", "--resident-ttl", ttl])
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    (
        String::from_utf8(out.stdout).unwrap().trim().to_string(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

/// A client about to start a second session over the same inputs is
/// told of the one that stands (the user, 2026-11-16). A session is
/// keyed by every option that changes an answer and by its
/// directory, so the same tree under another flag is materialized
/// again beside the first: two sessions over the Linux tree, 36 GB
/// each, on a machine of 62 GB, started by one flag's difference.
#[test]
fn a_second_session_over_the_same_inputs_is_announced() {
    let dir = fixture("second");
    let a = dir.join("a");
    let announced = "resident session: another one already stands over the same inputs (pid ";
    // the first session over the file: nothing to announce
    let (out, said) = qua_said(&a, "30", &["/n::", "f.json"]);
    assert_eq!(out, "7");
    assert!(!said.contains(announced), "{said}");
    // the same session again: another idle time is no other option,
    // and the target spelled in full names the same file. Nothing
    // starts, nothing is said.
    let whole = a.join("f.json");
    let (out, said) = qua_said(&a, "5", &["/n::", whole.to_str().unwrap()]);
    assert_eq!(out, "7");
    assert_eq!(said, "");
    // another option: a second session, and the first is named by
    // its process, its directory and its arguments without the query
    let (out, said) = qua_said(&a, "30", &["--frontier-bound", "2000000", "/n::", "f.json"]);
    assert_eq!(out, "7");
    assert!(said.contains(announced), "{said}");
    assert!(
        said.contains(" as: qua --resident --resident-ttl 30 f.json). This run starts a second"),
        "{said}"
    );
    assert!(said.contains("To end the first: kill "), "{said}");
    // the directory is an option too: the first session and the
    // second are both named
    let (out, said) = qua_said(&dir, "2", &["/n::", "a/f.json"]);
    assert_eq!(out, "7");
    let standing = said_pids(&said);
    assert_eq!(standing.len(), 2, "{said}");
    // other inputs: a session of their own, and nothing to announce
    let (out, said) = qua_said(&dir.join("b"), "2", &["/paragraph::", "text:t.txt"]);
    assert_eq!(out, "in b");
    assert!(!said.contains(announced), "{said}");
    // the two long-lived sessions are ended as the announcement says
    for pid in standing {
        end_session(pid);
    }
}

/// The processes an announcement names.
fn said_pids(said: &str) -> Vec<i32> {
    said.split("(pid ")
        .skip(1)
        .filter_map(|rest| rest.split(',').next()?.parse().ok())
        .collect()
}

/// End a session (SIGTERM): a test's long-lived sessions must not
/// outlive it.
fn end_session(pid: i32) {
    unsafe extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    unsafe {
        kill(pid, 15);
    }
}

fn qua_refused(cwd: &Path, args: &[&str]) -> String {
    let runtime = std::env::temp_dir().join(format!("quarb-resident-run-{}", std::process::id()));
    std::fs::create_dir_all(&runtime).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
        .env("QUARB_LOCALE", "C")
        .env("XDG_RUNTIME_DIR", &runtime)
        .current_dir(cwd)
        .args(["--resident", "--resident-ttl", "2"])
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        !out.status.success(),
        "{args:?} answered: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    String::from_utf8_lossy(&out.stderr).to_string()
}

/// A session is keyed by the root it was opened at and by the
/// environments it mounts (the review of 2026-11-10): a client that
/// named neither was answered by a session that had them, so it read
/// another tree, and ran a mounted program it had not mounted.
#[test]
fn a_session_is_keyed_by_its_root_and_its_environments() {
    let dir = fixture("reach");
    std::fs::write(dir.join("a/t.json"), r#"{"a": {"b": 1}, "c": 3}"#).unwrap();
    let a = dir.join("a");
    assert_eq!(qua(&a, &["/*:name", "t.json"]), "a\nc");
    assert_eq!(qua(&a, &["--root", "/a", "/*:name", "t.json"]), "b");
    assert_eq!(qua(&a, &["/*:name", "t.json"]), "a\nc");
    // the session that mounted the program answers its own client
    assert_eq!(qua(&a, &["/c:: | bin:cat", "t.json", "bin=exec:/bin"]), "3");
    // and no other: the client that mounted nothing is refused, as a
    // one-off is
    let e = qua_refused(&a, &["/c:: | bin:cat", "t.json"]);
    assert!(e.contains("'bin'"), "{e}");
}

/// A model's mounts under a resident session: the session mounts
/// what the model states, under the names as written (a mount name
/// is an identifier, and admits a dot). quai's daemon mode drives
/// this door; it handed the model's mounts over as inputs as well,
/// each name was mounted twice, and the session refused to start.
#[test]
fn a_session_mounts_what_its_model_states() {
    let dir = fixture("model");
    std::fs::write(
        dir.join("a/shelf.model"),
        "mount f.json=f.json;\nmount notes-1.0=text:t.txt;\n",
    )
    .unwrap();
    let a = dir.join("a");
    assert_eq!(qua(&a, &["--model", "shelf.model", "/f.json/n::"]), "7");
    assert_eq!(
        qua(&a, &["--model", "shelf.model", "/notes-1.0/paragraph::"]),
        "in a"
    );
    assert_eq!(
        qua(&a, &["--model", "shelf.model", "/* | :name"]),
        "f.json\nnotes-1.0"
    );
}

/// A standing session answers the moment it is asked. It napped
/// 200 ms between two looks at its socket, so a query that followed
/// another waited out the nap: every answer took 0.2 s whatever it
/// asked, and a one-line file answered slower with a session than
/// without one (found on 0.66.0). The fastest of ten is far under
/// that nap; the fastest, so a loaded machine does not fail it.
#[test]
fn a_standing_session_answers_without_a_fixed_wait() {
    let dir = fixture("wait");
    let a = dir.join("a");
    assert_eq!(qua(&a, &["/n::", "f.json"]), "7");
    let fastest = (0..10)
        .map(|_| {
            let asked = std::time::Instant::now();
            assert_eq!(qua(&a, &["/n::", "f.json"]), "7");
            asked.elapsed()
        })
        .min()
        .unwrap();
    assert!(
        fastest < std::time::Duration::from_millis(100),
        "the fastest of ten answers took {fastest:?}"
    );
}

/// A standing session over a git repository answers it as it stands
/// (the ruling of 2026-11-17): the session looks at the refs before
/// each query, so a commit, a tag and a branch made after its first
/// answer are there at the next, through every door. Before, each
/// listing was kept from its first read: `/HEAD` and `/commits/*`
/// answered the old state and `/commits/HEAD` the new.
#[test]
fn a_session_over_a_repository_answers_it_as_it_stands() {
    let dir = fixture("git-refs");
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .env("GIT_AUTHOR_NAME", "Ada")
            .env("GIT_AUTHOR_EMAIL", "ada@example.org")
            .env("GIT_COMMITTER_NAME", "Ada")
            .env("GIT_COMMITTER_EMAIL", "ada@example.org")
            .env("GIT_AUTHOR_DATE", "2020-01-01T00:00:00Z")
            .env("GIT_COMMITTER_DATE", "2020-01-01T00:00:00Z")
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-q", "-b", "master"]);
    git(&["commit", "-q", "--allow-empty", "-m", "canto 1"]);

    // the session starts here and reads the refs
    assert_eq!(qua(&dir, &["/HEAD | ::subject", "git:repo"]), "canto 1");
    assert_eq!(qua(&dir, &["/commits/* @| count", "git:repo"]), "1");
    assert_eq!(qua(&dir, &["/tags/* @| count", "git:repo"]), "0");

    // the repository moves under it (well inside the session's two
    // idle seconds: the same session answers what follows)
    git(&["commit", "-q", "--allow-empty", "-m", "canto 2"]);
    git(&["tag", "c02"]);
    git(&["branch", "earlier", "HEAD~1"]);
    assert_eq!(qua(&dir, &["/HEAD | ::subject", "git:repo"]), "canto 2");
    assert_eq!(
        qua(&dir, &["/branches/master | ::subject", "git:repo"]),
        "canto 2"
    );
    assert_eq!(qua(&dir, &["/commits/* @| count", "git:repo"]), "2");
    assert_eq!(qua(&dir, &["/tags/* | :name", "git:repo"]), "c02");
    assert_eq!(
        qua(&dir, &["/branches/* | :name", "git:repo"]),
        "earlier\nmaster"
    );
    assert_eq!(
        qua(&dir, &["/HEAD(->parent){;3} | ::subject", "git:repo"]),
        "canto 2\ncanto 1"
    );
}

/// A session is keyed by the seed, the plan, the budget and the
/// mappings it was started with (the review of 2026-11-23): a client
/// that asked for another seed was given the session's order, and
/// one that set a budget, its guard against a costly run, was
/// answered past it.
#[test]
fn a_session_is_keyed_by_its_seed_and_its_budget() {
    let dir = fixture("seed");
    std::fs::write(
        dir.join("a/works.json"),
        r#"{"works": [{"title": "Iliad"}, {"title": "Odyssey"}, {"title": "Histories"},
            {"title": "Faust"}, {"title": "Aeneid"}, {"title": "Inferno"}]}"#,
    )
    .unwrap();
    let a = dir.join("a");
    let shuffled = "/works/*::title @| shuffle";
    let alone = |seed: &str| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_qua"))
            .env("QUARB_LOCALE", "C")
            .current_dir(&a)
            .args(["--seed", seed, shuffled, "works.json"])
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    // each seed's session answers that seed's order, the one-off's
    assert_eq!(
        qua(&a, &["--seed", "7", shuffled, "works.json"]),
        alone("7")
    );
    assert_eq!(
        qua(&a, &["--seed", "9", shuffled, "works.json"]),
        alone("9")
    );
    assert_ne!(alone("7"), alone("9"));
    // a budget is held by the session a client meets
    assert_eq!(qua(&a, &["/works/*::title @| count", "works.json"]), "6");
    let refused = qua_refused(
        &a,
        &["--budget", "nodes=1", "/works/*::title", "works.json"],
    );
    assert!(refused.contains("the budget allows 1"), "{refused}");
}

/// A session is keyed by the level of what it tells beside its rows,
/// and each client paints what it is told (the review of 2026-11-23:
/// the key is a destructuring of the whole command line, and the
/// level, the colour and `--reproducible` were in no list). A client
/// that asked for `--diagnostics=error` after a plain one was told
/// the session's warnings; one that asked for `--color=always` was
/// answered unpainted, a session sending its lines plain.
#[test]
fn a_session_is_keyed_by_its_level_and_a_client_paints() {
    let dir = fixture("told");
    std::fs::write(
        dir.join("a/works.json"),
        r#"{"works": [{"title": "Iliad"}]}"#,
    )
    .unwrap();
    let a = dir.join("a");
    let q = "/works/*[1] | %(t = ::title) | :nope";
    let told = |flags: &[&str]| {
        let mut args = flags.to_vec();
        args.extend([q, "works.json"]);
        let (out, said) = qua_said(&a, "2", &args);
        format!("{out}\n{said}")
    };
    let plain = told(&[]);
    assert!(plain.contains("warning UNKNOWN_FIELD"), "{plain}");
    // another level: a session of its own, which tells no warning
    let quiet = told(&["--diagnostics=error"]);
    assert!(
        quiet.contains("null") && !quiet.contains("UNKNOWN_FIELD"),
        "{quiet}"
    );
    assert!(quiet.contains("resident session starting"), "{quiet}");
    // a colour: the plain client's session, painted by this client
    let painted = told(&["--color=always"]);
    assert!(
        painted.contains("\u{1b}[33mwarning\u{1b}[0m UNKNOWN_FIELD"),
        "{painted:?}"
    );
    assert!(!painted.contains("resident session starting"), "{painted}");
    // and the plain client is told as it was
    let plain = told(&[]);
    assert!(
        plain.contains("warning UNKNOWN_FIELD") && !plain.contains('\u{1b}'),
        "{plain:?}"
    );
}

/// Through a resident session a refusal is told as the one-off run
/// tells it: the code, the site and the message (ruling 2026-11-18:
/// "qua and quai should get the same line"). The bare message
/// was sent, and the client printed `Error: parse error: …`.
#[test]
fn a_sessions_refusal_keeps_its_code() {
    let dir = fixture("coded");
    let refused = qua_refused(&dir.join("a"), &["/n[", "f.json"]);
    assert!(
        refused.contains("error SYNTAX (query): parse error:"),
        "{refused}"
    );
    assert!(!refused.contains("Error: parse error"), "{refused}");
}

/// Each client of a resident session has a session of its own, its
/// settings and its memory beginning as the session was started; the
/// loaded data is what the clients share (ruling 2026-11-23). One
/// store served every client: a client's `session(--pretty=always)`
/// changed how the next one's records were printed, and one client
/// read what another had pushed with `| ,name`.
#[test]
fn each_client_of_a_session_has_a_session_of_its_own() {
    let dir = fixture("own");
    let a = dir.join("a");
    let record = "= %(n = 7; m = 8)";
    let plain = qua(&a, &[record, "f.json"]);
    assert_eq!(plain, "%(n = 7; m = 8)");
    qua(&a, &["session(--pretty=always)", "f.json"]);
    assert_eq!(qua(&a, &[record, "f.json"]), plain);
    // a push into the session's memory ends with its client (and a
    // query that ends in one prints nothing, ruling 2026-11-24)
    assert_eq!(qua(&a, &["= 5 | ,x", "f.json"]), "");
    let refused = qua_refused(&a, &["= $,x", "f.json"]);
    assert!(
        refused.contains("no value ',x' in the session memory"),
        "{refused}"
    );
}

/// A session is keyed by the grouping in force, which the environment
/// sets as the switch does: a session started under `QUARB_GROUPING=1`
/// answered every client of its locale with grouped digits, and a
/// client that set the variable was answered ungrouped by a session
/// started without it. The key held the switch `--grouping` alone
/// (the review of 2026-12-17, frontends B11). The offline switch is in
/// the key for the same reason, beside `--allow-shell`.
#[test]
fn a_session_is_keyed_by_the_grouping_in_force() {
    let dir = fixture("grouping");
    let a = dir.join("a");
    let runtime = std::env::temp_dir().join(format!("quarb-resident-run-{}", std::process::id()));
    std::fs::create_dir_all(&runtime).unwrap();
    let asked = |grouping: Option<&str>| {
        let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_qua"));
        c.env_remove("QUARB_GROUPING")
            .env("XDG_RUNTIME_DIR", &runtime)
            .current_dir(&a)
            .args(["--resident", "--resident-ttl", "2", "--locale", "de"])
            .args(["= 1234567.5", "f.json"])
            .stdin(std::process::Stdio::null());
        if let Some(g) = grouping {
            c.env("QUARB_GROUPING", g);
        }
        let out = c.output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    assert_eq!(asked(Some("1")), "1.234.567,5");
    assert_eq!(asked(None), "1234567,5");
    assert_eq!(asked(Some("1")), "1.234.567,5");
}

/// A layer written through a session has its table of mounts (spec:
/// The Provenance Layer, "The table of mounts gives, for each name a
/// source is mounted under, its mount string", "the table is what
/// lets the layer be read apart from the run"). The session ran every
/// query with no source text, so the table was empty beside entries
/// that name a mount: `"source": "x"` and `"mounts": {}`. And the
/// refusal of an output encoding is the coded line of the one-off run
/// (the review of 2026-12-17, frontends B10).
#[test]
fn a_sessions_layer_has_its_table_of_mounts() {
    let dir = fixture("mounts");
    std::fs::write(dir.join("a/g.json"), r#"{"n": 8}"#).unwrap();
    let args = ["--json", "--prov", "/x/n::", "x=f.json", "y=g.json"];
    let through = qua(&dir.join("a"), &args);
    assert!(
        through.contains(r#""mounts": {"x": "f.json", "y": "g.json"}"#),
        "{through}"
    );
    assert!(through.contains(r#""source": "x""#), "{through}");
    // a source mounted alone stands under the name its provenance
    // writes
    let apex = qua(&dir.join("a"), &["--json", "--prov", "/n::", "f.json"]);
    assert!(apex.contains(r#""mounts": {"f": "f.json"}"#), "{apex}");
    assert!(apex.contains(r#""source": "f""#), "{apex}");
    // an output encoding no label names
    let refused = qua_refused(&dir.join("a"), &["/n:: @| encoding(nosuch)", "f.json"]);
    assert!(
        refused.contains("error SYNTAX (query): parse error: encoding: unknown label"),
        "{refused}"
    );
    assert!(!refused.contains("Error: parse error"), "{refused}");
}

/// The file a layer is written to, and its sidecar's, are the
/// client's and no part of what a session is: "Whether a layer is
/// asked changes the run; where it is written does not" (the review
/// of 2026-12-17, frontends W6). The names were in the session's
/// key, so `--prov=a.csv` and `--prov=b.csv` over one tree started
/// two sessions and read the inputs twice. One session answers
/// them, and each client's layer goes to the file it named: the
/// names are sent with the query.
#[test]
fn clients_that_name_other_files_for_the_layer_share_a_session() {
    let dir = fixture("layer-files");
    let a = dir.join("a");
    std::fs::write(
        a.join("w.json"),
        r#"{"w": [{"t": "Faust"}, {"t": "Emma"}]}"#,
    )
    .unwrap();
    let (first, said) = qua_said(
        &a,
        "20",
        &[
            "--csv",
            "--prov=pa.csv",
            "--prov-meta=ma.json",
            "/w/*[1] | %(::t)",
            "w.json",
        ],
    );
    assert_eq!(first, "t\nFaust");
    assert!(said.contains("resident session starting"), "{said}");
    // another file for the layer, and no name for the sidecar: the
    // session that stands answers, and starts no second
    let (second, said) = qua_said(
        &a,
        "20",
        &["--csv", "--prov=pb.csv", "/w/*[2] | %(::t)", "w.json"],
    );
    assert_eq!(second, "t\nEmma");
    assert!(!said.contains("resident session"), "{said}");
    let read = |name: &str| std::fs::read_to_string(a.join(name)).unwrap();
    assert!(
        read("pa.csv").starts_with("t\n?w:/w/1::t@"),
        "{}",
        read("pa.csv")
    );
    assert!(
        read("pb.csv").starts_with("t\n?w:/w/2::t@"),
        "{}",
        read("pb.csv")
    );
    // each sidecar where its client put it, with its client's query
    assert!(read("ma.json").contains(r#""query": "/w/*[1] | %(::t)""#));
    assert!(read("pb.csv.meta.json").contains(r#""query": "/w/*[2] | %(::t)""#));
    // a client that asks no layer, or the layer in the answer, is
    // another session's: the asking is in the key
    let (plain, said) = qua_said(&a, "2", &["--csv", "/w/*[1] | %(::t)", "w.json"]);
    assert_eq!(plain, "t\nFaust");
    assert!(said.contains("resident session starting"), "{said}");
    // (which names the first, and the first is ended by it)
    assert_eq!(said_pids(&said).len(), 1, "{said}");
    for pid in said_pids(&said) {
        end_session(pid);
    }
}
