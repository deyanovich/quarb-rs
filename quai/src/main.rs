//! `quai` — interactive Quarb.
//!
//! A session REPL over one or more sources. Each accepted line is
//! labelled `&N` and becomes a reusable labelled fragment: later lines pick
//! it up as `&N` and continue through the pipe (`&2 | /name::`,
//! `&2 @| [pred]`, `&2 @| count`). The materialized source is opened
//! once and queried many times.
//!
//! The session logic lives in [`quarb_session`]; `quai` is its native
//! frontend, pairing a [`LocalExecutor`] with a [`MemStore`]. The
//! daemon-backed executor and a persisting store are separate
//! backends behind the same seam.

use anyhow::{Context, Result};
use clap::Parser;
use quarb_session::{
    DaemonExecutor, Doc, FileStore, LocalExecutor, MemStore, MountSpec, Options, Read, Reader,
    Session, Store,
};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

/// Interactive Quarb: each line becomes a labelled fragment
/// (&1, &2, …), reusable over a standing session.
#[derive(Parser)]
#[command(
    version,
    about,
    after_help = "The manual: `quai man` lists the commands, `quai man NAME` prints a command's page, \
                  `quai man '<=>'` a glyph's (a pipe, a sigil, an operator), by its marks or by its \
                  name (`quai man star unit`), `quai man syntax [KIND]` lists the glyphs; `--ru` for \
                  Russian. Inside a session: `man NAME`. The build: `quai version`, and `version` \
                  inside a session."
)]
struct Cli {
    /// Source paths: a directory (filesystem), a document
    /// (.json/.yaml/.toml/.csv/.tsv/.xml/.html/.md), a SQLite,
    /// spreadsheet, or archive file, a source file, or `git:PATH`.
    /// Several sources mount as named children of one root, so a
    /// single query — including a `<=>` join — spans them all;
    /// `NAME=TARGET` picks the mount name explicitly. A mount line
    /// (`mount NAME=TARGET`) adds a source mid-session.
    paths: Vec<String>,

    /// Include hidden entries (filesystem only).
    #[arg(long)]
    hidden: bool,

    /// Do not respect `.gitignore` / `.ignore` (filesystem only).
    #[arg(long = "no-ignore")]
    no_ignore: bool,

    /// Opt directory mounts into grafting: a directory's
    /// .json/.xml/.csv/… leaves graft their parsed tree as children.
    #[arg(long)]
    graft: bool,

    /// Disable grafting entirely: archive members and text columns
    /// stay opaque leaves; refused with the code: prefix.
    #[arg(long = "no-graft", conflicts_with = "graft")]
    no_graft: bool,

    /// Retired: the shell is the environment mount `sh=shell:`
    /// among the inputs (`sh:tr(a-z; A-Z)`); the switch refuses.
    #[arg(long, hide = true)]
    allow_shell: bool,

    /// The diagnostics shown after a line's cells: error, warning
    /// (the default), info or debug; `session(--diagnostics=…)` in a
    /// line moves it for the rest of the session.
    #[arg(long, value_name = "LEVEL", default_value = "warning")]
    diagnostics: String,

    /// `--diagnostics=info`, shorter.
    #[arg(long, conflicts_with_all = ["diagnostics", "debug"])]
    info: bool,

    /// `--diagnostics=debug`, shorter.
    #[arg(long, conflicts_with = "diagnostics")]
    debug: bool,

    /// Colour: the severity word of a diagnostic and the `error` of a
    /// refusal, on a terminal (`auto`, the default: the stream is a
    /// terminal, NO_COLOR unset, TERM not dumb), `always`, or
    /// `never`. The text never changes, so a piped session reads
    /// the same.
    #[arg(long, value_name = "WHEN", default_value = "auto")]
    color: qua::ColorMode,

    /// Pin the invocation instant `now()` denotes (ISO-8601). Default:
    /// the clock, read once at startup, so a session's `now()` is
    /// stable across lines.
    #[arg(long, value_name = "ISO")]
    now: Option<String>,

    /// Pin the seed of the session's random values (`rnd`,
    /// `sample`, `shuffle`): a whole number from 0. Every line then
    /// answers as a run with that seed, on every machine and in
    /// every release. Default: each line draws its own.
    #[arg(long, value_name = "N")]
    seed: Option<u64>,

    /// Seed the fragment table with definitions from a file
    /// before the session starts.
    #[arg(long, value_name = "FILE")]
    defs: Option<PathBuf>,

    /// A declared-references document: '{"refs": {"field":
    /// "container", ...}}' — the edges the substrate's own catalog
    /// does not hold, consumed by SQLite mounts (see `qua --help`).
    #[arg(long, value_name = "FILE")]
    refs: Option<PathBuf>,

    /// A model file declaring derived arbor structure over the
    /// source(s) — 'node'/'ref'/'rel'/'edge'/'mount' statements (see
    /// `qua --help`). The session runs every line against the
    /// enriched view.
    #[arg(long, value_name = "FILE")]
    model: Option<PathBuf>,
    /// Sentence bonds: a .desm file (repeatable; see `qua --help`),
    /// loaded for the session — the corpus: reading, `sentences`
    /// and `sc` agree on "Dr. Smith".
    #[arg(long, value_name = "FILE")]
    desm: Vec<PathBuf>,

    /// Back the session with a resident `qua` daemon: materialize the
    /// source once in a background process (shared across quai runs
    /// and with other clients) instead of in-process, and persist the
    /// fragment history under ~/.quarb. Best for expensive sources
    /// reused across sessions; for a RAM-sized source the default
    /// in-process mode is faster.
    #[arg(long)]
    daemon: bool,

    /// With --daemon, let the resident arbor warm-start from (and
    /// populate) the on-disk AST cache for source-code inputs. Cache
    /// and daemon are layers, not alternatives.
    #[arg(long)]
    cache: bool,

    /// Hold every line to a budget before it runs: `nodes=N`,
    /// `bytes=N`, `requests=N` and `strict`, comma-separated (a
    /// figure takes k/M/G or Ki/Mi/Gi; see `qua --help`). A line
    /// whose plan passes the bound is refused unrun; `:plan QUERY`
    /// prints a line's plan. In-process sessions only.
    #[arg(long, value_name = "SPEC")]
    budget: Option<String>,

    /// Run the cells of a .quai file in order, non-interactively, and
    /// print the transcript: `&N  <cell>` (continuation lines indented
    /// four spaces), then the cell's output indented four spaces, a
    /// blank line between cells; a cell ending in a session push
    /// prints nothing after its line.
    #[arg(long, value_name = "FILE.quai")]
    run: Option<PathBuf>,
}

/// What an in-session mount line needs to rebuild the executor; absent
/// under `--daemon` (the daemon's arbor is pinned at start).
struct Remount {
    specs: Vec<MountSpec>,
    opts: Options,
    now: (i64, u32),
    allow_shell: bool,
    /// The session's memory, one for the whole session: it holds
    /// the level and the seed the command line gave, and every
    /// executor a remount builds shares it. A fresh one was made at
    /// each rebuild, so a remount (`mount ?null=NA`, a mount line,
    /// `:follow`) lost what the session had pushed with `| ,name`
    /// and the level `session(--diagnostics=…)` had set.
    memory: quarb::SessionMemory,
    /// The environments mounted from the command line.
    environments: Vec<quarb::Environment>,
    /// The command libraries the session runs with: the linked ones
    /// and the `python:` mounts bound as libraries.
    libraries: Vec<std::sync::Arc<dyn quarb::CommandLibrary>>,
    /// The `--model` view, reapplied on every rebuild.
    model: Option<quarb_model::Model>,
    /// `:follow` rounds per line: 0 = off (the default — refs are
    /// only reported), `on` = 1, N = up to N rounds.
    follow_depth: usize,
    /// Documents fetched by `:follow`, mounted beside the local
    /// sources and keyed by URL so the arrow lands on them. They
    /// persist for the rest of the session.
    web: Vec<WebDoc>,
}

/// One `:follow`-fetched document.
struct WebDoc {
    name: String,
    url: String,
    format: String,
    text: String,
}

/// Whether a target names an adapter scheme (qua's dispatch) rather
/// than a file. `git:` stays with the session's own opener.
fn is_schemed(s: &str) -> bool {
    !s.starts_with("git:")
        && s.split_once(':').is_some_and(|(sch, _)| {
            sch.len() >= 2 && sch.chars().all(|c| c.is_ascii_alphanumeric() || c == '+')
        })
}

/// Open one mount spec through the session's opener (quarb-open:
/// the whole fleet — files, readings, archives, databases, `gcl:`,
/// `kafka:`, `neo4j://`, …).
fn build_doc(spec: &MountSpec, opts: &Options) -> Result<(Doc, bool)> {
    let schemed = is_schemed(&spec.path.to_string_lossy());
    // (a source that does not open is told under its code, the
    // mount named as it is written: `Doc::open_spec`)
    Ok((Doc::open_spec(spec, opts)?, schemed))
}

/// The paint of each stream, decided once from `--color`: the
/// diagnostics go to stdout with the cells, the refusals to stderr.
static OUT_PAINT: std::sync::OnceLock<qua::Paint> = std::sync::OnceLock::new();
static ERR_PAINT: std::sync::OnceLock<qua::Paint> = std::sync::OnceLock::new();

fn set_color(mode: qua::ColorMode) {
    let _ = OUT_PAINT.set(qua::Paint::decide(mode, std::io::stdout().is_terminal()));
    let _ = ERR_PAINT.set(qua::Paint::decide(mode, std::io::stderr().is_terminal()));
}

fn err_paint() -> qua::Paint {
    *ERR_PAINT
        .get_or_init(|| qua::Paint::decide(qua::ColorMode::Auto, std::io::stderr().is_terminal()))
}

fn out_paint() -> qua::Paint {
    *OUT_PAINT
        .get_or_init(|| qua::Paint::decide(qua::ColorMode::Auto, std::io::stdout().is_terminal()))
}

/// What follows the word `error` in a refusal's line. An error the
/// engine raises is told as its diagnostic's line, as every host
/// prints the record (rulings 2026-11-18): ` CODE (site): MESSAGE`
/// and the door to the code's remedy where it has one (`Give a
/// bound: man QUANTIFIER_BOUND`, a line of this session). Until 0.72
/// the session printed `error: MESSAGE` for every refusal. Under a
/// host's context the context opens the message; a failure that is
/// no engine error has no code and is told as before, `: MESSAGE`.
trait Refusal {
    /// With the causes under a host's error (`{e:#}`).
    fn told(&self) -> String;
    /// The error's own message alone (`{e}`).
    fn told_top(&self) -> String {
        self.told()
    }
}

/// A told line after its first word, which the session prints
/// itself.
fn after_error(line: String) -> String {
    line.strip_prefix("error").unwrap_or(&line).to_string()
}

impl Refusal for quarb::QuarbError {
    fn told(&self) -> String {
        after_error(self.diagnostic().line())
    }
}

impl Refusal for anyhow::Error {
    fn told(&self) -> String {
        // the engine's line, a host's context in front of the
        // message: the one teller every host tells by
        // (Whatever is told passes through the mask once more: the
        // engine's error is masked where it is made, and the context
        // a host lays in front of it and the words of an adapter's
        // driver are not.)
        if let Some(line) = quarb::diagnostic::told(self.as_ref()) {
            return after_error(quarb::target::masked(&line).into_owned());
        }
        // a line `qua` told already, code and all (the daemon's
        // executor hands it on): its first word is the session's
        // own, and was printed twice
        let text = format!("{self:#}");
        let text = quarb::target::masked(&text);
        match text.strip_prefix("error") {
            Some(rest) if rest.starts_with(' ') => rest.to_string(),
            _ => format!(": {text}"),
        }
    }
    fn told_top(&self) -> String {
        match quarb::diagnostic::told(self.as_ref()) {
            Some(line) => after_error(quarb::target::masked(&line).into_owned()),
            None => format!(": {}", quarb::target::masked(&self.to_string())),
        }
    }
}

impl Refusal for String {
    fn told(&self) -> String {
        format!(": {}", quarb::target::masked(self))
    }
}

impl Refusal for &str {
    fn told(&self) -> String {
        format!(": {self}")
    }
}

/// The `error` a refusal opens with, painted when stderr is.
fn error_prefix() -> String {
    ERR_PAINT
        .get_or_init(|| qua::Paint::decide(qua::ColorMode::Auto, std::io::stderr().is_terminal()))
        .error_word("error")
}

/// The level the command line asks for.
fn cli_level(cli: &Cli) -> Result<quarb::Severity> {
    qua::level_asked(&cli.diagnostics, cli.info, cli.debug)
}

/// Build the in-process executor over the current mount specs plus
/// any `:follow`-fetched documents, the `--model` view reapplied. It
/// is handed the session's one memory ([`Remount::memory`]), so what
/// the session pushed and the level it set outlive a remount. (A
/// wrapper of one expression, `seeded_memory`, stood between, under
/// these lines and under "a fresh session memory", which it had
/// ceased to make. The review of 2026-12-17, frontends D1.)
fn local_executor(remount: &Remount) -> Result<Box<LocalExecutor>> {
    // No source at all: the calculator session — a bare root for
    // expression-headed lines (`= expr`; spec: The Expression
    // Head). A mount line brings real sources in later; until then &N!
    // reads the same bare root as &N.
    if remount.specs.is_empty() && remount.web.is_empty() {
        return Ok(Box::new(
            LocalExecutor::new(Doc::bare(), remount.now, remount.allow_shell)
                .with_environments(remount.environments.clone())
                .with_libraries(remount.libraries.clone())
                .with_model(remount.model.clone())
                .with_session(remount.memory.clone()),
        ));
    }
    let mut schemed = false;
    let mut doc = match (remount.specs.as_slice(), remount.web.is_empty()) {
        ([one], true) if one.name.is_none() => {
            let (doc, sch) = build_doc(one, &remount.opts)?;
            schemed |= sch;
            doc
        }
        (many, _) => {
            let mut parts: Vec<(String, Option<String>, Doc)> = Vec::new();
            for spec in many {
                let (doc, sch) = build_doc(spec, &remount.opts)?;
                schemed |= sch;
                // The opener's rule names a source with no name,
                // as the session's own mount line does: its file's
                // stem, the readings in front and the options set
                // aside. A URL and a source's own scheme
                // (`kafka:topic`) give no file's name, and need one
                // written. (Every word before a colon was taken for
                // a scheme, so `text:proem.txt` was refused here and
                // mounted at `/proem` by `mount text:proem.txt`; and
                // the stem was the whole string's, so
                // `t.csv?null=N.A` stood at `/t.csv?null=N`. The
                // review of 2026-12-17, frontends B6.)
                let name = spec.name.clone().unwrap_or_else(|| {
                    default_name(&spec.path.to_string_lossy()).unwrap_or_default()
                });
                if name.is_empty() {
                    anyhow::bail!(
                        "'{}': a scheme target in a mount needs an explicit \
                         name — spell it NAME={}",
                        spec.path.display(),
                        spec.path.display()
                    );
                }
                // (with its target: the mount answers a file's
                // modification time as its nodes' instant)
                parts.push((name, Some(spec.path.display().to_string()), doc));
            }
            // The fetched documents mount beside the locals, each
            // declaring its URL so the arrow lands on it and its
            // relative hrefs join correctly.
            for w in &remount.web {
                let mut doc = Doc::parse(&w.text, &w.format)
                    .with_context(|| format!("parsing '{}' ({})", w.name, w.url))?;
                doc.attach_url(&w.url);
                parts.push((w.name.clone(), None, doc));
            }
            Doc::mount_docs_at(parts)?
        }
    };
    let urls: Vec<(String, String)> = remount
        .web
        .iter()
        .map(|w| (w.name.clone(), w.url.clone()))
        .collect();
    let roots = doc.url_roots(&urls);
    doc.declare_identities(&urls);
    // Live re-reads (&N!) re-open through the file path machinery,
    // which scheme targets bypass — and fetched documents are not
    // re-fetched: those sessions read the standing snapshot for
    // both &N and &N!.
    if schemed || !remount.web.is_empty() {
        // (one source of a scheme of its own, mounted alone: the
        // name a provenance gives it, which an executor that cannot
        // read its source again does not make itself)
        let apex = match (remount.specs.as_slice(), remount.web.is_empty()) {
            ([one], true) if one.name.is_none() => {
                Some(quarb::target::source_name(&one.path.display().to_string()))
            }
            _ => None,
        };
        return Ok(Box::new(
            LocalExecutor::new(doc, remount.now, remount.allow_shell)
                .with_apex_source(apex)
                .with_model(remount.model.clone())
                .with_url_roots(roots)
                .with_environments(remount.environments.clone())
                .with_libraries(remount.libraries.clone())
                .with_session(remount.memory.clone()),
        ));
    }
    Ok(Box::new(
        LocalExecutor::with_respec(
            doc,
            remount.now,
            remount.allow_shell,
            remount.specs.clone(),
            remount.opts.clone(),
        )
        .with_environments(remount.environments.clone())
        .with_model(remount.model.clone())
        .with_libraries(remount.libraries.clone())
        .with_session(remount.memory.clone()),
    ))
}

/// An engine error that ends a session before its first line (a
/// mount argument the engine refuses) is told as a cell's is, under
/// its code: `error SYNTAX (mount): parse error: …`. Any other
/// failure of the start is the runtime's `Error: …` with its causes.
fn main() -> Result<()> {
    let r = run();
    if let Err(e) = &r {
        if quarb::diagnostic::told(e.as_ref()).is_some() {
            eprintln!("{}{}", error_prefix(), e.told_top());
        } else {
            // the runtime's own layout, `Error: …` with its causes,
            // through the mask (handed to the runtime as it was, a
            // target that no opener took was printed whole: `quai
            // 'host=… password=…'` printed the password)
            eprintln!("Error: {}", quarb::target::masked(&format!("{e:?}")));
        }
        std::process::exit(1);
    }
    Ok(())
}

fn run() -> Result<()> {
    // The manual is a line of a session here: a diagnostic's tail
    // names it so (`Narrow first: man SORT_NOT_PUSHED`).
    quarb::diagnostic::set_manual_door("man");
    // The build, for the root word `version`: the commit and what is
    // compiled in are qua's, whose library this program is built on.
    quarb::man::set_build(quarb::man::Build {
        name: "quai",
        version: env!("CARGO_PKG_VERSION"),
        commit: qua::BUILD_COMMIT,
        has: qua::compiled_in(),
    });
    // Offline kaiv resolution by default, as in qua: registry
    // imports come from built-ins, local bases, or the warm cache
    // — never a surprise fetch. `KAIV_OFFLINE=0` opts back in.
    if std::env::var_os("KAIV_OFFLINE").is_none() {
        unsafe {
            std::env::set_var("KAIV_OFFLINE", "1");
        }
    }
    // A refusal is a message, as in qua: `RUST_BACKTRACE=1` is a
    // panic's; an error's stack is asked for by `RUST_LIB_BACKTRACE=1`.
    qua::errors_without_stacks();
    // `quai man [--ru] [NAME | GLYPH | syntax]`: the manual from the
    // shell, as `qua man` is — the text `:man` answers inside a
    // session. Read before the arguments are parsed, where `man`
    // was taken for a source to mount ("reading man: No such file").
    let argv: Vec<String> = std::env::args().collect();
    // `quai version`: the build, as the line `version` of a session
    // answers it.
    if argv.len() == 2 && argv[1] == "version" {
        println!("{}", quarb::man::version());
        return Ok(());
    }
    if argv.get(1).map(String::as_str) == Some("man") {
        let args: Vec<&str> = argv[2..].iter().map(String::as_str).collect();
        return match quarb::man::man(&args) {
            Ok(text) => {
                println!("{text}");
                Ok(())
            }
            Err(e) => Err(anyhow::anyhow!("{e}")),
        };
    }
    let mut cli = Cli::parse();
    set_color(cli.color);
    // A --model file may declare its own sources; parse it and inject
    // the mounts (relative targets resolved against the model file's
    // directory) as NAME=TARGET inputs, ahead of any positional ones.
    // The mounts the model states, by the input each is injected
    // as: the name as the statement gives it, never read back by
    // the command line's narrower `NAME=TARGET` rule.
    let mut stated: std::collections::HashMap<String, MountSpec> = Default::default();
    let model = match &cli.model {
        Some(path) => {
            let m = quarb_model::parse_model_file(path)
                .map_err(|e| qua::model_refusal(format!("parsing model {}", path.display()), e))?;
            // the model's mounts as the session's inputs, as qua
            // hands them over (a nameless one its target alone)
            for mt in qua::model_inputs(&m, path, &cli.paths)?.into_iter().rev() {
                if let Some(name) = &mt.name {
                    stated.insert(mt.input.clone(), MountSpec::stated(name, &mt.target));
                }
                cli.paths.insert(0, mt.input);
            }
            Some(m)
        }
        None => None,
    };
    if cli.paths.is_empty() && cli.daemon {
        anyhow::bail!("--daemon needs at least one source (a directory, a document, or git:PATH)");
    }
    // A budget holds a line to its plan, and a session through a
    // daemon does not plan (the daemon runs the line where it
    // stands): the pair is refused once, here. (The session started
    // and refused every line, "this session's executor does not
    // plan". The review of 2026-12-17, frontends B14.)
    if cli.daemon && cli.budget.is_some() {
        anyhow::bail!(
            "--budget holds each line to its plan, and a session through --daemon does not \
             plan: leave --daemon out (--budget is for a session in this process), or \
             --budget"
        );
    }
    // The raw inputs go to a daemon as written (qua takes its own
    // environment mounts off them); the local session takes them
    // off here, from the command line only.
    let raw_paths: Vec<PathBuf> = cli.paths.iter().map(PathBuf::from).collect();
    let mut environments: Vec<quarb::Environment> = Vec::new();
    let mut kept = Vec::new();
    for p in std::mem::take(&mut cli.paths) {
        match quarb::Environment::parse_mount(&p) {
            // a source: `NAME=TARGET` under a name no bare path step
            // spells is refused by name, as qua refuses it
            None => {
                if let Some(e) = quarb::refused_mount_name(&p) {
                    return Err(e.with_site("mount").into());
                }
                // read once, by its text alone, as qua reads it
                kept.push(qua::read_mount_string(&p)?.raw_text())
            }
            Some(Ok(e)) => {
                if environments.iter().any(|x| x.alias == e.alias) {
                    anyhow::bail!(
                        "two environments mounted as '{}'; give each its own alias",
                        e.alias
                    );
                }
                environments.push(e);
            }
            // the engine's refusal of the argument keeps its type on
            // the way up: `main` tells it under its code
            Some(Err(e)) => return Err(e.with_site("mount").into()),
        }
    }
    cli.paths = kept;
    if cli.allow_shell {
        anyhow::bail!(
            "--allow-shell is retired: mount the shell, sh=shell:, and write sh:tr(a-z; A-Z)"
        );
    }
    if environments.iter().any(|e| e.kind == quarb::EnvKind::Shell) {
        cli.allow_shell = true;
    }
    // The linked libraries and the python: mounts bound as
    // libraries, as qua binds them.
    let libraries = qua::session_libraries(&environments)?;
    let specs: Vec<MountSpec> = cli
        .paths
        .iter()
        .map(|a| {
            stated
                .get(a)
                .cloned()
                .unwrap_or_else(|| MountSpec::parse(a))
        })
        .collect();
    let mut remount: Option<Remount> = None;
    let session = if cli.daemon {
        // The daemon holds the arbor (via `qua --resident`); the store
        // persists the fragment history across runs. Raw args pass
        // through: `qua` itself understands NAME=TARGET.
        // The daemon reads the model itself and mounts what it
        // states: handing it those mounts as inputs too mounted each
        // name twice, and the resident session refused to start.
        let own: Vec<PathBuf> = raw_paths
            .iter()
            .filter(|p| p.to_str().is_none_or(|a| !stated.contains_key(a)))
            .cloned()
            .collect();
        let executor = Box::new(
            DaemonExecutor::new(
                own,
                cli.now.clone(),
                cli.hidden,
                cli.no_ignore,
                cli.graft,
                cli.no_graft,
                cli.cache,
                cli.refs.clone(),
                cli.model.clone(),
            )?
            .with_flags({
                // the session's seed, level and mappings, as `qua` reads
                // them
                let mut more = Vec::new();
                if let Some(seed) = cli.seed {
                    more.push(format!("--seed={seed}"));
                }
                more.push(format!("--diagnostics={}", cli_level(&cli)?.word()));
                for f in &cli.desm {
                    more.push("--desm".to_string());
                    more.push(f.display().to_string());
                }
                more
            }),
        );
        let store: Box<dyn Store> = match FileStore::new(&raw_paths) {
            Ok(fs) => Box::new(fs),
            Err(_) => Box::new(MemStore),
        };
        Session::new(executor, store)
    } else {
        let now = bind_now(cli.now.as_deref())?;
        let bonds = if cli.desm.is_empty() {
            None
        } else {
            let mut b = syndesmos::Syndesmos::empty();
            for f in &cli.desm {
                b.extend(qua::load_bonds(f)?);
            }
            Some(std::rc::Rc::new(b))
        };
        quarb::set_sentence_bonds(
            bonds
                .clone()
                .map(|b| b as std::rc::Rc<dyn quarb::SentenceBonds>),
        );
        let opts = Options {
            hidden: cli.hidden,
            respect_ignore: !cli.no_ignore,
            graft: cli.graft,
            no_graft: cli.no_graft,
            refs: cli.refs.clone(),
            allow_shell: cli.allow_shell,
            bonds,
        };
        let ctx = Remount {
            specs,
            opts,
            now,
            allow_shell: cli.allow_shell,
            memory: {
                let memory = quarb::session_memory();
                memory.borrow_mut().diagnostics = cli_level(&cli)?;
                memory.borrow_mut().seed = cli.seed;
                memory
            },
            environments,
            libraries,
            model: model.clone(),
            // Batteries included: the arrow in a hand-typed line is
            // the consent, so an interactive session follows refs
            // by default (one round). A piped session stays off —
            // nobody is watching a script fetch (:follow on opts
            // in; the refs note says so).
            follow_depth: usize::from(std::io::stdin().is_terminal()),
            web: Vec::new(),
        };
        let executor = local_executor(&ctx)?;
        remount = Some(ctx);
        Session::new(executor, Box::new(MemStore))
    };
    let session = std::rc::Rc::new(std::cell::RefCell::new(session));
    // A model's own `def`/`macro` statements come first, then --defs.
    // (told as `qua` tells it: the file named in front of the
    // engine's message)
    if let (Some(m), Some(path)) = (&model, &cli.model)
        && !m.defs_text.trim().is_empty()
    {
        session
            .borrow_mut()
            .seed_defs(&m.defs_text)
            .with_context(|| format!("parsing definitions in {}", path.display()))?;
    }
    if let Some(p) = &cli.defs {
        let text = std::fs::read_to_string(p)
            .map_err(|e| qua::file_not_opened("defs", "definitions", p, e))?;
        session
            .borrow_mut()
            .seed_defs(&text)
            .with_context(|| format!("parsing definitions in {}", p.display()))?;
    }
    if let Some(spec) = &cli.budget {
        let b = quarb::plan::Budget::parse(spec).map_err(|e| anyhow::anyhow!("--{e}"))?;
        session.borrow_mut().set_budget(Some(b));
    }
    if let Some(file) = &cli.run {
        return run_file(&session, &mut remount, file);
    }
    let sources = if cli.paths.is_empty() {
        "a bare root — calculator session; lines open with '= expr', 'mount TARGET' adds a source"
            .to_string()
    } else {
        cli.paths.join(", ")
    };
    let mode = if cli.daemon {
        "daemon-backed"
    } else {
        "in-process"
    };
    println!(
        "quai — interactive Quarb over {sources} ({mode}).  :help for commands, :quit (or Ctrl-D) to leave."
    );
    repl(&session, &mut remount)
}

/// Bind the invocation instant: `--now` pins it; otherwise the clock,
/// read once, so every `now()` in the session denotes one point — and
/// the adapters resolve their relative windows against the same one.
/// `quai --run FILE.quai SOURCES…` (the replayer's contract): the
/// file's cells — blocks of lines indented four spaces, a blank line
/// between them — run in order over the session, and the transcript
/// is printed as the guides show it: `&N  <first line>`, the
/// continuation lines and the output indented four spaces, a blank
/// line after each cell; a cell whose last command is a session push
/// prints nothing after its lines; a refusal prints as `error: …`.
/// The notebook shape (spec: .quai; the playground's `?src=` door
/// reads the same file): a block whose lines are not indented is
/// Markdown prose, skipped in silence; a cell whose first token is a
/// model-file keyword is a MODEL CELL, applied to the session — its
/// `mount NAME=TARGET;` statements mount sources (a relative target
/// against the file's directory; a URL stays as it is), its other
/// statements join the session's model — and takes its ordinal with
/// no output; a `def`/`macro` cell extends the fragment table and
/// takes its ordinal the same way (spec: .quai, Numbering).
fn run_file(
    session: &std::rc::Rc<std::cell::RefCell<Session>>,
    remount: &mut Option<Remount>,
    file: &Path,
) -> Result<()> {
    let text = std::fs::read_to_string(file)
        .map_err(|e| qua::file_not_opened("run", "notebook", file, e))?;
    // the file's cells, its prose passed over (the one splitter of
    // a `.quai` file, the engine's: the converter to a Jupyter
    // notebook splits by it too)
    let cells: Vec<Vec<String>> = quarb::quai_blocks(&text)
        .into_iter()
        .filter_map(|block| match block {
            quarb::QuaiBlock::Cell(lines) => Some(lines),
            quarb::QuaiBlock::Prose(_) => None,
        })
        .collect();
    // A file with no cell runs nothing, and says so beside the empty
    // transcript (the user's ruling of 2026-12-16). The status stays
    // what it is: nothing failed.
    if cells.is_empty() {
        let d = quarb::Diagnostic::warning(
            quarb::diagnostic::NO_CELL,
            "run",
            format!(
                "{} holds no cell, so nothing ran: a cell is a block of lines that are all \
                 indented by four spaces or a tab, with a blank line between it and any prose; \
                 a block in a ``` fence is prose",
                file.display()
            ),
        );
        if d.severity.shown_at(session.borrow().diagnostics_level()) {
            eprintln!("{}", err_paint().line(&d));
        }
    }
    let base_dir = file.parent();
    let mut failed = false;
    for cell in cells {
        let mut q = cell.join("\n");
        // What the cell is, as every host of a session reads one
        // (`Session::read`).
        let read = session.borrow().read(&q, Reader::Cell);
        // A manual cell (`man sort`): the page, as a session's line
        // answers it. It is no query: it takes no ordinal, so the
        // labels of the cells after it are the ones every host gives.
        if let Read::Manual(page) = &read {
            println!("    {}", cell[0]);
            match page {
                Ok(text) => text.lines().for_each(|l| println!("    {l}")),
                Err(e) => {
                    failed = true;
                    println!("    error{}", e.told_top());
                }
            }
            println!();
            continue;
        }
        let n = session.borrow().line_no();
        println!("&{n}  {}", cell[0]);
        for l in &cell[1..] {
            println!("    {l}");
        }
        match read {
            // A file names its cell: `&_` and `&-N` are the
            // interactive forms (ruling 2026-11-11), and "the
            // previous cell" would break in silence when cells are
            // reordered. So is the stored result's suffix of 0.74
            // refused, and a stored result of a line that has not
            // run. The cell takes its number, so the labels still
            // match the file's.
            Read::Refused(why) => {
                failed = true;
                println!("    error: {why}");
                session.borrow_mut().commit(&q, Vec::new());
                println!();
                continue;
            }
            // Definitions alone go to the table. (A cell that holds
            // a definition and its query is a query, run whole below
            // as `qua` and the browser session run it.)
            Read::Definitions(text) => {
                if let Err(e) = session.borrow_mut().add_def(&text) {
                    failed = true;
                    println!("    error{}", e.told());
                    // the cell takes its number, as every refused
                    // cell does: the next one was labelled with it
                    // again
                    session.borrow_mut().commit(&q, Vec::new());
                }
                println!();
                continue;
            }
            // A model cell: mounts and declarations, no output but
            // what the session's rules tell of its mounts (the drop
            // of an apex mount, a mount that took another's place).
            Read::Model(cell) => {
                match apply_model_cell(session, remount, &cell, base_dir, Some("model cell")) {
                    Ok(applied) => {
                        let level = session.borrow().diagnostics_level();
                        for d in applied
                            .warnings
                            .iter()
                            .filter(|d| d.severity.shown_at(level))
                        {
                            println!("    {}", out_paint().line(d));
                        }
                    }
                    Err(e) => {
                        failed = true;
                        println!("    error{}", e.told());
                    }
                }
                session.borrow_mut().commit(&q, Vec::new());
                println!();
                continue;
            }
            // `remount`: every source read again. No output but what
            // the session's rules tell of it, as a model cell has.
            Read::Remount => {
                let read = remount_all(&mut session.borrow_mut(), remount);
                match read {
                    Ok((_, told)) => tell_in_cell(&session.borrow(), &told),
                    Err(e) => {
                        failed = true;
                        println!("    error{}", e.told());
                    }
                }
                session.borrow_mut().commit(&q, Vec::new());
                println!();
                continue;
            }
            // `unmount NAME …`: the named mounts leave. (What the
            // line is told was dropped here: the sources read again
            // and the origins lost were said at the terminal alone.)
            Read::Unmount(gone) => {
                let left = unmount(&mut session.borrow_mut(), remount, &gone);
                match left {
                    Ok((_, told)) => tell_in_cell(&session.borrow(), &told),
                    Err(e) => {
                        failed = true;
                        println!("    error{}", e.told());
                    }
                }
                session.borrow_mut().commit(&q, Vec::new());
                println!();
                continue;
            }
            // `&N=` replays line N's stored result and takes the next
            // number (spec: .quai; `:help`).
            Read::Stored(n) => {
                let cells = session.borrow().frozen(n).cloned();
                match cells {
                    Some(cells) => {
                        let memory = session.borrow().session_memory();
                        for c in &cells {
                            for l in c.display_in(memory.as_ref()).lines() {
                                println!("    {l}");
                            }
                        }
                        session.borrow_mut().record_frozen(n, cells);
                    }
                    None => {
                        failed = true;
                        println!("    error: &{n}= has no captured result (line {n} hasn't run)");
                        session.borrow_mut().commit(&q, Vec::new());
                    }
                }
                println!();
                continue;
            }
            // `&N!` re-runs line N against a freshly read source.
            Read::Query {
                text: live,
                fresh: true,
            } => {
                let result = session.borrow().eval_fresh(&live);
                match result {
                    Ok(cells) => {
                        // (with the lines of the provenance layer
                        // under each result where the session asks)
                        for text in session.borrow().printed(&cells) {
                            for l in text.lines() {
                                println!("    {l}");
                            }
                        }
                        print_diagnostics(&session.borrow(), "    ");
                        session.borrow_mut().commit(&live, cells);
                    }
                    Err(e) => {
                        failed = true;
                        println!("    error{}", e.told());
                        session.borrow_mut().commit(&live, Vec::new());
                    }
                }
                println!();
                continue;
            }
            // (a stored result heading a pipeline is run as its
            // literals and the tail)
            Read::Query { text, fresh: false } => q = text,
            // (taken above; a mount line that names a target is a
            // model cell in a file)
            Read::Manual(_) | Read::Mount(_) => {}
        }
        // a session push and a `session(…)` that sets answer nothing:
        // no line after them (the engine yields no thread; the guard
        // here keeps the transcript's shape whatever the host prints)
        // (asked of the parsed line: the text was split at its last
        // `|` and tested for a comma, so a cell whose string held
        // the two, `= "a |,b"`, printed nothing)
        let silent = session.borrow().closes_with_session_push(&q)
            || (q.trim_start().starts_with("session(") && !q.contains('|'));
        // (the line is run as the prompt runs it. It was run on the
        // browser hosts' path, which hands back an HTML grid beside
        // the cells for a line that closes in `@| pretty`, and the
        // grid was printed in the cells' place: a transcript held a
        // `<table>` where the prompt and `qua` print the text table.
        // The review of 2026-12-17, frontends B13.)
        let result = session.borrow().eval(&q);
        match result {
            Ok(cells) => {
                if !silent {
                    for text in session.borrow().printed(&cells) {
                        for l in text.lines() {
                            println!("    {l}");
                        }
                    }
                }
                print_diagnostics(&session.borrow(), "    ");
                session.borrow_mut().commit(&q, cells);
            }
            Err(e) => {
                failed = true;
                println!("    error{}", e.told());
                session.borrow_mut().commit(&q, Vec::new());
            }
        }
        println!();
    }
    if failed {
        std::process::exit(1);
    }
    Ok(())
}

/// The reading schemes a mount target may open with, as on the
/// command line (`text:FILE`, `corpus:DIR`, `lit:FILE`, `koine:FILE`):
/// a relative path behind one resolves against the file's directory.
/// (The model's own list: this one lacked `lines`, `code` and `web`.)
const READING_SCHEMES: &[&str] = quarb_model::READINGS;

/// What a model cell or a mount line did to the session's sources.
struct Applied {
    /// What the line is told: the drop of an apex mount, a mount
    /// that took another's place.
    warnings: Vec<quarb::Diagnostic>,
    /// The sources that stood and stay, read again with the line.
    read_again: Vec<String>,
}

/// The name a target with none takes beside other sources (the
/// opener's rule, one for every host).
fn default_name(target: &str) -> Option<String> {
    qua::default_mount_name(target)
}

/// A standing target under other options (the opener's rule), the
/// files the options name resolved as the target itself is.
fn target_under_options(old: &str, options: &str, base_dir: Option<&Path>) -> String {
    let target = qua::target_under_options(old, options);
    if options.is_empty() || qua::split_database_url(old).is_some() {
        target
    } else {
        resolve_option_files(&target, base_dir)
    }
}

/// Apply a mount line's strings to the session's sources under the
/// session's rules ([`quarb_session::mounting`]: a mount over an apex
/// mount drops it, named mounts accumulate, a standing name is
/// replaced, options alone read a source again). Returns the specs
/// as they stood, for the caller to put back where the executor over
/// the new ones is refused, and what the line is told.
fn take_mounts(
    ctx: &mut Remount,
    incoming: &[quarb::MountString],
    base_dir: Option<&Path>,
) -> Result<(Vec<MountSpec>, quarb_session::mounting::Mounting)> {
    use quarb_session::mounting::{Host, Standing, mount_into};
    let before = ctx.specs.clone();
    let standing: Vec<Standing> = before
        .iter()
        .map(|s| Standing {
            name: s.name.clone(),
            target: s.path.to_string_lossy().into_owned().into(),
        })
        .collect();
    let under = |old: &str, options: &str| target_under_options(old, options, base_dir);
    let host = Host {
        default_name: &default_name,
        under_options: &under,
    };
    let mounting = mount_into(&standing, incoming, &host).map_err(|why| anyhow::anyhow!(why))?;
    ctx.specs = mounting
        .sources
        .iter()
        .map(|s| match &s.name {
            Some(name) => MountSpec::stated(name, s.target.raw()),
            None => MountSpec {
                name: None,
                path: std::path::PathBuf::from(s.target.raw()),
            },
        })
        .collect();
    Ok((before, mounting))
}

/// Where the session's sources stand, as a mount line says it: an apex mount at the root, named mounts each at its name.
fn mounted_line(ctx: &Remount) -> String {
    match ctx.specs.as_slice() {
        [one] if one.name.is_none() && ctx.web.is_empty() => {
            "/ (an apex mount: the one source is the root)".to_string()
        }
        specs => specs
            .iter()
            .map(|s| format!("/{}", mounted_name(s)))
            .chain(ctx.web.iter().map(|w| format!("/{}", w.name)))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// Apply a model cell, or a mount line, to the session: parse it as
/// a model's text, mount what it mounts under the session's rules
/// (relative targets against `base_dir`), join its declarations to
/// the session's model, seed its defs, and rebuild the executor.
/// `context` opens a refusal's sentence ("model cell"); a line of
/// the session gives none, its refusal's site naming the statement
/// already (`error MODEL_SYNTAX (mount): the mount statement …`).
fn apply_model_cell(
    session: &std::rc::Rc<std::cell::RefCell<Session>>,
    remount: &mut Option<Remount>,
    text: &str,
    base_dir: Option<&Path>,
    context: Option<&'static str>,
) -> Result<Applied> {
    let within = |e: anyhow::Error| match context {
        Some(context) => e.context(context),
        None => e,
    };
    let m = quarb_model::parse_model(text).map_err(|e| match (context, e.code()) {
        (None, Some(_)) => anyhow::Error::new(e.into_error()),
        (None, None) => anyhow::anyhow!("{e}"),
        (Some(context), _) => qua::model_refusal(context, e),
    })?;
    let Some(ctx) = remount else {
        anyhow::bail!("a model cell needs an in-process session (not --daemon)");
    };
    let mut incoming: Vec<quarb::MountString> = Vec::new();
    for mt in &m.mounts {
        let name = (!mt.name.is_empty()).then(|| mt.name.clone());
        // `mount NAME=?options` (ruling 2026-11-12; a mount string
        // since 0.76): the source that stands as NAME, read again
        // under the options; the name may be left out where one
        // source is mounted.
        if mt.target.raw().starts_with('?') {
            incoming.push(quarb::MountString {
                name,
                target: mt.target.clone(),
            });
            continue;
        }
        // A reading scheme ahead of a relative path (`text:tom.txt`,
        // `corpus:dir/`) resolves the path against the file's
        // directory too, scheme kept; a URL or an absolute path
        // stays: the model's own resolver, which looks behind every
        // reading, as `qua` calls it. (An arm here took the first
        // reading off by hand and asked it for the rest, to the same
        // answer. The review of 2026-12-17, frontends D2.)
        let target = quarb_model::resolve_mount_target(mt.target.raw(), base_dir);
        let target = resolve_option_files(&target, base_dir);
        if quarb::Environment::is_environment_target(&target) {
            anyhow::bail!(
                "mount '{}' names an environment ({target}); environments are mounted \
                 from the command line only",
                mt.name
            );
        }
        // what stands before a colon is a reading or a source this
        // build opens, or the mount is refused (never a file)
        qua::read_mount_string(&target)
            .map_err(|e| within(anyhow::Error::new(e.with_site("mount"))))?;
        incoming.push(quarb::MountString {
            name,
            target: target.into(),
        });
    }
    let specs_before = ctx.specs.clone();
    // (asked of the reading that stands, before the line replaces
    // it: the values filed with origins answer none afterwards)
    let origins_at_stake = session.borrow().origins_at_stake();
    let (mut warnings, read_again) = if incoming.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        let mounting = take_mounts(ctx, &incoming, base_dir)?.1;
        (mounting.warnings, mounting.read_again)
    };
    if origins_at_stake {
        quarb_session::mounting::say_origins_lost(&mut warnings);
    }
    let before = ctx.model.clone();
    let merged = match ctx.model.take() {
        None => m.clone(),
        Some(mut base) => {
            base.absorb(&m);
            base
        }
    };
    ctx.model = Some(merged);
    // The cell is checked where it is applied, against the sources
    // it stands over: a declaration they refuse (a `ref` whose target
    // is not there) was taken, and every later cell told the refusal
    // as its own. A cell that is refused leaves the session as it
    // was, its model too (a mount that failed left the declarations
    // in).
    let built = local_executor(ctx).and_then(|executor| {
        match context {
            Some(context) => executor.check_model().context(context)?,
            None => executor.check_model()?,
        }
        // The cell's definitions are read with the session's table
        // before anything is replaced. (They were read after the new
        // executor was in place: `mount x=more.json; def &a: /x;`
        // with `&a` defined was refused, took no label, and the
        // sources were the new ones all the same, with neither the
        // line `mounted:` nor the warning of the apex dropped. The
        // review of 2026-12-17, frontends B5.)
        if !m.defs_text.trim().is_empty() {
            session
                .borrow()
                .check_defs(&m.defs_text)
                .context("parsing definitions in the model cell")?;
        }
        Ok(executor)
    });
    match built {
        Ok(executor) => session.borrow_mut().set_executor(executor),
        Err(e) => {
            ctx.specs = specs_before;
            ctx.model = before;
            return Err(e);
        }
    }
    if !m.defs_text.trim().is_empty() {
        session
            .borrow_mut()
            .seed_defs(&m.defs_text)
            .context("parsing definitions in the model cell")?;
    }
    Ok(Applied {
        warnings,
        read_again,
    })
}

/// A mount target with the files its options name resolved as the
/// target itself is: a relative one against the notebook's
/// directory (`base_dir`), a URL or an absolute path left alone.
/// Such a file was read against the working directory, so a notebook
/// run from another directory failed its mount and the cells after
/// it answered nothing.
/// (The model's own resolver, which `qua` calls too.)
fn resolve_option_files(target: &str, base_dir: Option<&Path>) -> String {
    quarb_model::resolve_option_files(target, base_dir)
}

/// The name a spec is mounted under: its alias, else its file's
/// stem (a reading prefix and the options after `?` set aside).
fn mounted_name(spec: &MountSpec) -> String {
    if let Some(name) = &spec.name {
        return name.clone();
    }
    let target = spec.path.to_string_lossy();
    let path = match qua::target_options(&target) {
        Some((path, _)) => path,
        None => &target,
    };
    let path = match path.split_once(':') {
        Some((scheme, rest)) if READING_SCHEMES.contains(&scheme) => rest,
        _ => path,
    };
    std::path::Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn bind_now(spec: Option<&str>) -> Result<(i64, u32)> {
    let now = match spec {
        Some(text) => {
            let (secs, nanos, _) = quarb::temporal::parse_iso(text)
                .ok_or_else(|| anyhow::anyhow!("--now needs an ISO-8601 instant, got '{text}'"))?;
            (secs, nanos)
        }
        None => {
            let since = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            (since.as_secs() as i64, since.subsec_nanos())
        }
    };
    quarb::set_invocation_instant(now.0, now.1);
    Ok(now)
}

fn repl(
    session: &std::rc::Rc<std::cell::RefCell<Session>>,
    remount: &mut Option<Remount>,
) -> Result<()> {
    use rustyline::error::ReadlineError;
    let color = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    // A real line editor: backspace, arrow keys, and Up/Down history
    // all work regardless of the terminal's erase-char quirks — and
    // Tab completes: the session answers from its live arbor (real
    // children, real annotations), the stdlib registry otherwise.
    let mut rl = rustyline::Editor::<QuaiHelper, rustyline::history::DefaultHistory>::new()?;
    rl.set_helper(Some(QuaiHelper {
        session: std::rc::Rc::clone(session),
    }));
    loop {
        let prompt = if color {
            format!("\x1b[36m&{}\x1b[0m ", session.borrow().line_no())
        } else {
            format!("&{} ", session.borrow().line_no())
        };
        let input = match rl.readline(&prompt) {
            Ok(l) => l,
            Err(ReadlineError::Interrupted) => continue, // Ctrl-C: drop the line
            Err(ReadlineError::Eof) => {
                println!();
                break;
            }
            Err(e) => {
                eprintln!("{}: {e}", error_prefix());
                break;
            }
        };
        let line = input.trim();
        if line.is_empty() {
            continue;
        }
        let _ = rl.add_history_entry(line); // Up/Down recalls prior lines
        // A `:` command (a query cannot start with a lone `:`); the
        // manual's and the build's are lines of the session.
        if line.starts_with(':') && !line.starts_with("::") && quarb::man::line(line).is_none() {
            if command(&mut session.borrow_mut(), remount, line) {
                break;
            }
            continue;
        }
        // What the line is, as every host of a session reads it
        // (`Session::read`): the manual, a re-read of a mounted
        // source, `&_` and `&-N` resolved to their labels, a
        // definition, a line's stored result or its live reading, a
        // query.
        let read = session.borrow().read(line, Reader::Line);
        match read {
            Read::Manual(Ok(text)) => println!("{text}"),
            // a word the manual does not know is an error, told as
            // the runner tells it (it went to the output with no
            // word before it)
            Read::Manual(Err(e)) => eprintln!("{}{}", error_prefix(), e.told_top()),
            // The mount statement as a line (the user's rulings of
            // 2026-12-01): applied as a notebook's model cell
            // applies it, under the session's rules, so the same
            // text mounts in a file and at the prompt. It takes its
            // ordinal and answers nothing but where the sources
            // stand; a refused one leaves the session as it was and
            // takes none. (A line that named a target was told that
            // the line only reads a source again, and pointed at
            // the `:mount` command, retired since.)
            Read::Mount(text) => {
                if remount.is_none() {
                    eprintln!(
                        "{}: a mount line changes the sources of an in-process session; under \
                         --daemon the arbor is pinned at start: restart quai with the sources \
                         it should have",
                        error_prefix()
                    );
                } else {
                    match apply_model_cell(&session, remount, &text, None, None) {
                        Ok(applied) => {
                            session.borrow_mut().commit(line, Vec::new());
                            // (a line that reads a source again
                            // under options says where the sources
                            // stand as one that brings a source
                            // does: it reads every source again too,
                            // and it printed nothing)
                            if let Some(ctx) = remount.as_ref() {
                                println!(
                                    "mounted: {}{}",
                                    mounted_line(ctx),
                                    quarb_session::mounting::read_again_said(&applied.read_again)
                                );
                            }
                            tell(&session.borrow(), &applied.warnings);
                        }
                        Err(e) => eprintln!("{}{}", error_prefix(), e.told()),
                    }
                }
            }
            // `remount`: every source read again as it was mounted.
            // It takes its ordinal, as a mount line does.
            // (the session's borrow ends with the statement: held
            // across the match it poisoned the commit)
            Read::Remount => {
                let read = remount_all(&mut session.borrow_mut(), remount);
                match read {
                    Ok((said, told)) => {
                        session.borrow_mut().commit(line, Vec::new());
                        println!("{said}");
                        tell(&session.borrow(), &told);
                    }
                    Err(e) => eprintln!("{}{}", error_prefix(), e.told()),
                }
            }
            // `unmount NAME …`: the named mounts leave. It takes its
            // ordinal, as a mount line does.
            Read::Unmount(gone) => {
                let left = unmount(&mut session.borrow_mut(), remount, &gone);
                match left {
                    Ok((said, told)) => {
                        session.borrow_mut().commit(line, Vec::new());
                        println!("{said}");
                        tell(&session.borrow(), &told);
                    }
                    Err(e) => eprintln!("{}{}", error_prefix(), e.told()),
                }
            }
            Read::Refused(e) => eprintln!("{}{}", error_prefix(), e.told_top()),
            // A definition extends the fragment table but is not
            // itself run.
            Read::Definitions(text) => {
                if let Err(e) = session.borrow_mut().add_def(&text) {
                    eprintln!("{}{}", error_prefix(), e.told());
                }
            }
            // (the snapshot is cloned out before the session is
            // borrowed again to record the replay: a borrow held
            // across the match scrutinee poisoned every later line)
            Read::Stored(n) => {
                let cells = session.borrow().frozen(n).cloned();
                match cells {
                    Some(cells) => {
                        let memory = session.borrow().session_memory();
                        for c in &cells {
                            println!("{}", c.display_in(memory.as_ref()));
                        }
                        session.borrow_mut().record_frozen(n, cells);
                    }
                    None => eprintln!(
                        "{}: &{n}= has no captured result (line {n} hasn't run)",
                        error_prefix()
                    ),
                }
            }
            Read::Query { text, fresh } => {
                run_and_commit(&mut session.borrow_mut(), remount, &text, fresh)
            }
            // A line that opens with a statement of the model grammar
            // is a model cell (the user's ruling of 2026-12-22,
            // IM107): its declarations join the session's model as
            // they would stand in a model file, checked against the
            // sources where they are applied. It takes its ordinal
            // and answers nothing but what a mount among its
            // statements, or the sources read again, has to tell. A
            // refused one leaves the session as it was and takes
            // none.
            Read::Model(text) => {
                if remount.is_none() {
                    eprintln!(
                        "{}: a model statement changes the model of an in-process session; \
                         under --daemon the arbor is pinned at start: restart quai with the \
                         model it should have ('--model FILE')",
                        error_prefix()
                    );
                } else {
                    match apply_model_cell(&session, remount, &text, None, None) {
                        Ok(applied) => {
                            session.borrow_mut().commit(line, Vec::new());
                            let again =
                                quarb_session::mounting::read_again_said(&applied.read_again);
                            if !again.is_empty()
                                && let Some(ctx) = remount.as_ref()
                            {
                                println!("mounted: {}{again}", mounted_line(ctx));
                            }
                            tell(&session.borrow(), &applied.warnings);
                        }
                        Err(e) => eprintln!("{}{}", error_prefix(), e.told()),
                    }
                }
            }
        }
    }
    Ok(())
}

/// The rustyline helper: Tab asks the session. Completion is the
/// only non-default behavior — hints, highlighting, and validation
/// stay stock (live line-coloring via quarb::highlight is a
/// recorded idea, not yet wired).
struct QuaiHelper {
    session: std::rc::Rc<std::cell::RefCell<Session>>,
}

impl rustyline::completion::Completer for QuaiHelper {
    type Candidate = rustyline::completion::Pair;

    fn complete(
        &self,
        line: &str,
        pos: usize,
        _ctx: &rustyline::Context<'_>,
    ) -> rustyline::Result<(usize, Vec<Self::Candidate>)> {
        let cands = self.session.borrow().complete(line, pos);
        // Replace from the start of the word under the cursor.
        let head = &line[..pos.min(line.len())];
        let mut start = head
            .rfind(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
            .map_or(0, |i| {
                i + head[i..].chars().next().map_or(1, char::len_utf8)
            });
        // Register spellings carry their `$`; widen the span so the
        // typed sigil isn't doubled.
        if start > 0
            && head[..start].ends_with('$')
            && !cands.is_empty()
            && cands.iter().all(|c| c.text.starts_with('$'))
        {
            start -= 1;
        }
        Ok((
            start,
            cands
                .into_iter()
                .map(|c| rustyline::completion::Pair {
                    display: c.text.clone(),
                    replacement: c.text,
                })
                .collect(),
        ))
    }
}

impl rustyline::hint::Hinter for QuaiHelper {
    type Hint = String;
}
impl rustyline::highlight::Highlighter for QuaiHelper {}
impl rustyline::validate::Validator for QuaiHelper {}
impl rustyline::Helper for QuaiHelper {}

/// Fetch one external reference: a plain GET, the format from the
/// content type, else a shape sniff. The raw bytes as served — the
/// curl view, not a rendered DOM (that is the browser extension's
/// grab).
fn fetch_web(url: &str) -> Result<(String, String)> {
    const CAP: u64 = 10_000_000;
    // under the offline switch a link is not followed off this
    // machine (the shared agent would refuse it too; this says why)
    quarb_http::check_url(url)
        .map_err(|why| anyhow::anyhow!("{}: {why}", quarb::target::redact(url)))?;
    let resp = quarb_http::agent()
        .get(url)
        .timeout(std::time::Duration::from_secs(30))
        .call()
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let ct = resp.content_type().to_ascii_lowercase();
    let mut text = String::new();
    use std::io::Read;
    resp.into_reader()
        .take(CAP + 1)
        .read_to_string(&mut text)
        .context("reading the body")?;
    if text.len() as u64 > CAP {
        anyhow::bail!("too large (the cap is {CAP} bytes)");
    }
    let t = text.trim_start();
    let format = if ct.contains("html") {
        "html"
    } else if ct.contains("json") {
        "json"
    } else if ct.contains("xml") {
        "xml"
    } else if t.starts_with('{') || t.starts_with('[') {
        "json"
    } else if t.to_ascii_lowercase().starts_with("<!doctype html") || t.starts_with("<html") {
        "html"
    } else if t.starts_with('<') {
        "xml"
    } else {
        "text"
    };
    Ok((format.to_string(), text))
}

/// Acquire the run's unresolved external references and re-run the
/// line — up to `follow_depth` rounds. Returns the query text the
/// final result belongs to.
fn follow_refs(
    session: &mut Session,
    remount: &mut Option<Remount>,
    q: &str,
) -> (String, Option<anyhow::Result<Vec<quarb_session::Cell>>>) {
    let q = q.to_string();
    let mut result = None;
    let mut rounds = 0;
    loop {
        let refs = session.refs();
        if refs.is_empty() {
            break;
        }
        let Some(ctx) = remount.as_mut() else {
            eprintln!(
                "note: {} external reference(s) not mounted — under --daemon the \
                 arbor is pinned at start",
                refs.len()
            );
            break;
        };
        if rounds >= ctx.follow_depth {
            let shown: Vec<&str> = refs.iter().take(3).map(String::as_str).collect();
            let more = refs.len().saturating_sub(3);
            eprintln!(
                "note: {} external reference(s) not mounted: {}{} — {}",
                refs.len(),
                shown.join(", "),
                if more > 0 {
                    format!(" (+{more})")
                } else {
                    String::new()
                },
                if ctx.follow_depth == 0 {
                    ":follow on acquires and re-runs"
                } else {
                    ":follow N raises the rounds"
                },
            );
            break;
        }
        // Over an apex mount nothing is followed (the user's ruling
        // of 2026-12-01): a followed page is a named mount, and an
        // apex mount stands alone. (The source was moved under its
        // file's name and the line re-run with its paths rewritten.)
        if ctx.web.is_empty() && matches!(ctx.specs.as_slice(), [one] if one.name.is_none()) {
            let source = ctx.specs[0].path.to_string_lossy().into_owned();
            let name = default_name(&source).unwrap_or_else(|| "NAME".to_string());
            eprintln!(
                "note: {} external reference(s) not followed: the session's source is an apex \
                 mount, and a followed page is a named mount beside the others; give the \
                 source a name to follow from it ('mount {name}={source}', or start quai with \
                 '{name}={source}')",
                refs.len()
            );
            break;
        }
        rounds += 1;
        let mut fetched = 0;
        for url in &refs {
            let taken: std::collections::HashSet<&str> =
                ctx.web.iter().map(|w| w.name.as_str()).collect();
            let mut n = 1;
            while taken.contains(format!("page{n}").as_str()) {
                n += 1;
            }
            match fetch_web(url) {
                Ok((format, text)) => {
                    eprintln!("followed: /page{n} <- {url} ({format})");
                    ctx.web.push(WebDoc {
                        name: format!("page{n}"),
                        url: url.clone(),
                        format,
                        text,
                    });
                    fetched += 1;
                }
                Err(e) => eprintln!("follow: {}: {e:#}", quarb::target::redact(url)),
            }
        }
        if fetched == 0 {
            break;
        }
        match local_executor(ctx) {
            Ok(executor) => session.set_executor(executor),
            Err(e) => {
                eprintln!("{} rebuilding the mount: {e:#}", error_prefix());
                break;
            }
        }
        result = Some(session.eval(&q));
        if result.as_ref().is_some_and(|r| r.is_err()) {
            break;
        }
    }
    (q, result)
}

/// Evaluate a query line (against the standing arbor, or `fresh` for a
/// live re-read), follow any external references the run surfaced,
/// print the result, and register it as `&N`.
fn run_and_commit(session: &mut Session, remount: &mut Option<Remount>, q: &str, fresh: bool) {
    let mut result = if fresh {
        session.eval_fresh(q)
    } else {
        session.eval(q)
    };
    let mut q = q.to_string();
    if result.is_ok() {
        let (q2, followed) = follow_refs(session, remount, &q);
        q = q2;
        if let Some(r) = followed {
            result = r;
        }
    }
    match result {
        Ok(cells) => {
            // under the session's `pretty` setting, as the runner
            // and `qua` print: `session(--pretty=always)` was
            // accepted here and not applied
            // (and, where the session asks, the lines of the
            // provenance layer under each result)
            for text in session.printed(&cells) {
                println!("{text}");
            }
            print_diagnostics(session, "");
            let n = session.line_no();
            if !session.commit(&q, cells) {
                eprintln!("note: &{n} is not referenceable (its shape can't be a fragment's body)");
            }
        }
        Err(e) => eprintln!("{}{}", error_prefix(), e.told()),
    }
}

/// The diagnostics the last evaluation raised beside its answer,
/// down to the session's level (`session(--diagnostics=…)`), each on
/// its own line after the cell's lines (spec: Diagnostics — a
/// diagnostic belongs to the cell that raised it).
fn print_diagnostics(session: &Session, indent: &str) {
    let level = session.diagnostics_level();
    let paint = out_paint();
    for d in session.diagnostics() {
        if d.severity.shown_at(level) {
            println!("{indent}{}", paint.line(&d));
        }
    }
}

/// What a mount line is told by the session's rules, down to the
/// session's level, as the diagnostics of a query are printed.
fn tell(session: &Session, warnings: &[quarb::Diagnostic]) {
    let level = session.diagnostics_level();
    for d in warnings.iter().filter(|d| d.severity.shown_at(level)) {
        println!("{}", out_paint().line(d));
    }
}

/// What a line is told in a notebook's cell: as [`tell`], under the
/// cell, as a model cell's mounts are told.
fn tell_in_cell(session: &Session, warnings: &[quarb::Diagnostic]) {
    let level = session.diagnostics_level();
    for d in warnings.iter().filter(|d| d.severity.shown_at(level)) {
        println!("    {}", out_paint().line(d));
    }
}

/// `remount` (the user's ruling of 2026-12-01: "re-reading the file
/// from disk for example, or reloading the page"): every source read
/// again as it was mounted, target and options, the pages `:follow`
/// fetched among them. The memory and the history stay. Returns the
/// line that says what was read, and what the line is told: where the
/// memory holds values with origins, that they answer none after the
/// read (the user's ruling of 2026-12-19, AS170). The read itself is
/// the line's work and is told by no info.
fn remount_all(
    session: &mut Session,
    remount: &mut Option<Remount>,
) -> Result<(String, Vec<quarb::Diagnostic>)> {
    let Some(ctx) = remount else {
        anyhow::bail!(
            "remount reads the sources of an in-process session again; under --daemon '&N!' \
             runs a line against the source read again"
        );
    };
    // a page that no longer answers keeps the text it had: the
    // session is told, and the other sources are read
    let mut fetched = Vec::with_capacity(ctx.web.len());
    for w in &ctx.web {
        match fetch_web(&w.url) {
            Ok((format, text)) => fetched.push(Some((format, text))),
            Err(e) => {
                eprintln!(
                    "note: /{} keeps what it held: {}: {e:#}",
                    w.name,
                    quarb::target::redact(&w.url)
                );
                fetched.push(None);
            }
        }
    }
    let before: Vec<(String, String)> = ctx
        .web
        .iter()
        .map(|w| (w.format.clone(), w.text.clone()))
        .collect();
    for (w, new) in ctx.web.iter_mut().zip(fetched) {
        if let Some((format, text)) = new {
            w.format = format;
            w.text = text;
        }
    }
    match local_executor(ctx) {
        Ok(executor) => {
            // (asked of the reading that stands, before the line
            // replaces it)
            let told = if session.origins_at_stake() {
                vec![quarb_session::mounting::origins_lost_info("remount")]
            } else {
                Vec::new()
            };
            session.set_executor(executor);
            Ok((format!("remounted: {}", mounted_line(ctx)), told))
        }
        Err(e) => {
            for (w, (format, text)) in ctx.web.iter_mut().zip(before) {
                w.format = format;
                w.text = text;
            }
            Err(e)
        }
    }
}

/// `unmount NAME …` (the user's ruling of 2026-12-01): the named
/// mounts leave the session, a page `:follow` fetched among them by
/// its name; the memory and the history stay. Refused, the session is
/// as it was. Returns the line that says what left and what stands.
fn unmount(
    session: &mut Session,
    remount: &mut Option<Remount>,
    gone: &[String],
) -> Result<(String, Vec<quarb::Diagnostic>)> {
    use quarb_session::mounting::{Host, Origin, Standing, unmount_from};
    let Some(ctx) = remount else {
        anyhow::bail!(
            "unmount changes the sources of an in-process session; under --daemon the arbor \
             is pinned at start: restart quai with the sources it should have"
        );
    };
    // the sources and the followed pages, each a named mount
    let mut standing: Vec<Standing> = ctx
        .specs
        .iter()
        .map(|s| Standing {
            name: s.name.clone(),
            target: s.path.to_string_lossy().into_owned().into(),
        })
        .collect();
    standing.extend(ctx.web.iter().map(|w| Standing {
        name: Some(w.name.clone()),
        target: w.url.clone().into(),
    }));
    let under = |old: &str, options: &str| target_under_options(old, options, None);
    let host = Host {
        default_name: &default_name,
        under_options: &under,
    };
    let left = unmount_from(&standing, gone, &host).map_err(|why| anyhow::anyhow!(why))?;
    let (specs_before, web_before) = (ctx.specs.clone(), ctx.web.len());
    let sources = specs_before.len();
    let mut specs = Vec::new();
    let mut web_kept = Vec::new();
    for (source, origin) in left.sources.iter().zip(&left.origin) {
        let Origin::Kept(was) = *origin else {
            continue;
        };
        if was < sources {
            // beside others every source bears its name
            let mut spec = specs_before[was].clone();
            spec.name = source.name.clone();
            specs.push(spec);
        } else {
            web_kept.push(was - sources);
        }
    }
    let web_all: Vec<WebDoc> = std::mem::take(&mut ctx.web);
    let mut web_gone = Vec::new();
    for (at, w) in web_all.into_iter().enumerate() {
        if web_kept.contains(&at) {
            ctx.web.push(w);
        } else {
            web_gone.push(w);
        }
    }
    ctx.specs = specs;
    // `unmount` is refused where it would leave a declaration of the
    // session's model with no target, a source that a `ref` points to
    // (the user's ruling of 2026-12-22, IM108: "agreed, (a)"). The
    // line was taken, and every line after it was refused under
    // UNKNOWN_TARGET until the source was mounted again, a
    // calculation among them. A source that no declaration points to
    // leaves as before, the reference's own side too.
    let built = local_executor(ctx).and_then(|executor| match executor.check_model() {
        Err(e) => match target_left_empty(&e) {
            Some(declaration) => Err(anyhow::anyhow!(
                "{} {} the target of a declaration of the session's model, {declaration}, \
                 and {} mounted; another source is put at such a name by a mount under it, \
                 'mount NAME=TARGET'",
                gone.iter()
                    .map(|n| format!("/{n}"))
                    .collect::<Vec<_>>()
                    .join(", "),
                if gone.len() == 1 { "is" } else { "hold" },
                if gone.len() == 1 { "stays" } else { "stay" },
            )),
            // (any other finding of the check is the next line's to
            // tell, as it was)
            None => Ok(executor),
        },
        Ok(()) => Ok(executor),
    });
    match built {
        Ok(executor) => {
            let origins_at_stake = session.origins_at_stake();
            session.set_executor(executor);
            let stands = if ctx.specs.is_empty() && ctx.web.is_empty() {
                "nothing is mounted".to_string()
            } else {
                format!(
                    "mounted: {}{}",
                    mounted_line(ctx),
                    quarb_session::mounting::read_again_said(&left.read_again)
                )
            };
            let said = format!(
                "unmounted: {}; {stands}",
                gone.iter()
                    .map(|n| format!("/{n}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            let mut warnings = left.warnings;
            if origins_at_stake {
                quarb_session::mounting::say_origins_lost(&mut warnings);
            }
            Ok((said, warnings))
        }
        Err(e) => {
            // as it was: the followed pages back in their places
            let mut web = std::mem::take(&mut ctx.web);
            web.extend(web_gone);
            debug_assert_eq!(web.len(), web_before);
            ctx.web = web;
            ctx.specs = specs_before;
            Err(e)
        }
    }
}

/// The declaration that the model's check found with no target
/// (UNKNOWN_TARGET), as the check quotes it, `ref /books/*::author
/// --> /authors/row[::name = $]`: `None` for any other finding.
fn target_left_empty(e: &anyhow::Error) -> Option<String> {
    let found = e
        .chain()
        .find_map(|cause| cause.downcast_ref::<quarb::QuarbError>())?
        .diagnostic();
    if found.code != quarb::diagnostic::UNKNOWN_TARGET {
        return None;
    }
    // (the check closes its sentence with the declaration in
    // parentheses)
    let quoted = found
        .message
        .rfind(" (")
        .map(|at| found.message[at + 2..].trim_end_matches(')').to_string())
        .filter(|d| !d.is_empty());
    Some(match quoted {
        Some(declaration) => format!("'{declaration}'"),
        None => found.message.clone(),
    })
}

/// Handle a `:` command; returns true to exit the loop.
fn command(session: &mut Session, remount: &mut Option<Remount>, line: &str) -> bool {
    // `:mount`, retired in 0.76 (the user's ruling of 2026-12-01: "If
    // the language has a mount statement, then what is the point of
    // :mount"): the statement is a line of the session, and the
    // command is refused with that line.
    if line == ":mount" || line.starts_with(":mount ") {
        let arg = line.strip_prefix(":mount").unwrap_or_default().trim();
        eprintln!(
            "{}: ':mount' is retired in 0.76: the mount statement is a line of the session, \
             'mount {}'",
            error_prefix(),
            if arg.is_empty() { "NAME=TARGET" } else { arg }
        );
        return false;
    }
    if let Some(arg) = line.strip_prefix(":plan ").map(str::trim)
        && !arg.is_empty()
    {
        match session.plan_text(arg) {
            Ok(text) => print!("{text}"),
            Err(e) => eprintln!("{}{}", error_prefix(), e.told()),
        }
        return false;
    }
    if line == ":follow" || line.starts_with(":follow ") {
        let arg = line.strip_prefix(":follow").unwrap_or_default().trim();
        match remount {
            None => println!(
                "note: :follow is in-process only — under --daemon the arbor is \
                 pinned at start"
            ),
            Some(ctx) => {
                match arg {
                    "" => {}
                    "off" => ctx.follow_depth = 0,
                    "on" => ctx.follow_depth = 1,
                    n => match n.parse::<usize>() {
                        Ok(v) => ctx.follow_depth = v,
                        Err(_) => {
                            println!("usage: :follow [on|off|N] — rounds of acquisition per line");
                            return false;
                        }
                    },
                }
                println!(
                    "follow: {} — a line's unresolved external references (::href-->) {}",
                    match ctx.follow_depth {
                        0 => "off".to_string(),
                        1 => "on (1 round)".to_string(),
                        n => format!("on ({n} rounds)"),
                    },
                    if ctx.follow_depth == 0 {
                        "are reported, not fetched"
                    } else {
                        "are fetched, mounted, and the line re-runs"
                    },
                );
                if ctx.follow_depth > 0
                    && ctx.web.is_empty()
                    && matches!(ctx.specs.as_slice(), [one] if one.name.is_none())
                {
                    println!(
                        "note: the session's source is an apex mount, and nothing is followed \
                         from one: a followed page is a named mount; give the source a name \
                         first ('mount NAME=TARGET')"
                    );
                }
            }
        }
        return false;
    }
    // the manual, with the colon or without: `man sort` is the line
    // every host of a session takes (the browser's have no colon
    // commands)
    if let Some(page) = quarb::man::line(line) {
        match page {
            Ok(text) => println!("{text}"),
            Err(e) => eprintln!("{}{}", error_prefix(), e.told_top()),
        }
        return false;
    }
    match line {
        ":q" | ":quit" => return true,
        ":help" | ":?" => {
            // (the head line: the user's note of 2026-12-01, "for
            // puzzled users thinking the colon is a field projection")
            println!(
                "  (a line that opens with ':' is a command of quai's own, in the manner of vim's \
                 ex-commands and Jupyter's magics: it steps outside Quarb, and its colon is no \
                 projection)\n  \
                 <query>       run a query; its result is labelled &N and reusable\n  \
                 &N            re-run line N (a labelled fragment); continue with a pipe: &N | /key::\n  \
                 &N=           replay line N's stored output (as it was when it ran)\n  \
                 &N!           re-run line N live — re-reads the source; diverges from &N= under drift\n  \
                 &_            the line before this one (the last that ran), as &N: &_ | count, &_=, &_!\n  \
                 &-N           the line N back: &-1 is &_, &-2 the one before it\n  \
                 def &x: …;    add a named fragment to the session\n  \
                 mount STRING… mount sources by their mount strings, [NAME=][READING:]TARGET[?OPTIONS]: mount lib=shelf.json authors=authors.csv\n  \
                 \x20             a source alone with no name is the root (an apex mount); a mount over it drops it, named mounts add up, a standing name is replaced\n  \
                 mount NAME=?OPTIONS  read a mounted source again under options: mount grain=?null=NA&decimal=comma (one source: mount ?…)\n  \
                 remount       read every source again as it was mounted\n  \
                 unmount NAME… take named mounts away: unmount authors\n  \
                 :follow [on|off|N]  acquisition rounds per line for ::href--> refs (interactive default: on)\n  \
                 :plan QUERY   price a query before it runs: its static plan as kaiv (--budget sets the bound)\n  \
                 man [NAME]    the manual: every command, one command's page, a glyph's (man <=>, man @|), man syntax [KIND] for the glyphs; --ru for Russian (also :man)\n  \
                 :history      show the fragment table (&1, &2, …)\n  \
                 :reset        clear the history and restart numbering\n  \
                 :quit         leave (also Ctrl-D)"
            );
        }
        ":history" => {
            let h = session.history();
            if h.trim().is_empty() {
                println!("(no history yet)");
            } else {
                print!("{h}");
            }
        }
        ":reset" => session.reset(),
        other => println!("unknown command '{other}' (:help lists them)"),
    }
    false
}
