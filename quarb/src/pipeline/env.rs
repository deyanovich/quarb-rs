//! Environments: namespaces of commands the host mounts beside the
//! built-ins (spec: Environment Commands, Environment Mounts). An
//! environment command is `ALIAS:name(operands; options)`; the
//! prefix is required, and the mount is the opt-in — honoured only
//! from the host's side (`qua … go=exec:~/go/bin sh=shell:`), never
//! from query text.
//!
//! Every kind fills one contract: resolution (what a name denotes),
//! translation (operands as words in order, options first in the
//! callee's own form, the void option onto nothing) and framing
//! (after `|` once per thread on the topic's text, stdout minus one
//! trailing newline as the value; after `@|` once over the context,
//! one line per thread on stdin, every stdout line a value, each
//! carrying the shared regulae). The text kinds, `exec:` and
//! `shell:`, run here; `python:`, a module file or an import path
//! with the native framing, is parsed here and bound by the host,
//! which mounts the module as a command library under the alias
//! (qua's `python` feature, through quarb-pyvalue): the module's
//! functions become commands, the input the first positional
//! parameter unless `$_` places it, options the keyword arguments,
//! a raised exception a failed call.
pub use crate::syntax::registry::split_env;

use crate::syntax::ast::{Arg, FnCall};
use crate::value::Value;

/// A kind of environment: how its names resolve, how a call is
/// translated and framed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnvKind {
    /// `exec:DIR` — the programs of a directory, each a command
    /// under its file name; `exec:PROGRAM` — one program, a command
    /// under its own name.
    Exec,
    /// `shell:` — the user's shell (`$SHELL`, else `sh`): its
    /// functions and aliases beside the path. `--allow-shell` is
    /// `sh=shell:` under its older name.
    Shell,
    /// `python:MODULE.py` / `python:pkg.module` — a Python module,
    /// its functions the commands, with the native framing. Bound
    /// by the host at mount time; an interpreter alone is no target.
    Python,
}

/// One mounted environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Environment {
    /// The prefix the pipeline uses (`sh` in `sh:tr`).
    pub alias: String,
    pub kind: EnvKind,
    /// The kind's target: a directory or a program for `exec:`,
    /// nothing for `shell:`, a module file or an import path for
    /// `python:`.
    pub target: String,
}

/// The environment schemes, as a mount's `SCHEME:` prefix spells
/// them.
pub const SCHEMES: &[&str] = &["exec", "shell", "python"];

impl Environment {
    /// Whether a mount target names an environment rather than a
    /// source (`exec:…`, `shell:`, `python:…`).
    pub fn is_environment_target(target: &str) -> bool {
        target
            .split_once(':')
            .is_some_and(|(scheme, _)| SCHEMES.contains(&scheme))
    }

    /// Parse a host's mount `ALIAS=SCHEME:TARGET`. `None` when the
    /// argument is not an environment mount at all (a source);
    /// `Some(Err)` when it is one but malformed, or a kind not yet
    /// built.
    pub fn parse_mount(arg: &str) -> Option<crate::Result<Environment>> {
        let (alias, target) = arg.split_once('=')?;
        if !Self::is_environment_target(target) {
            return None;
        }
        Some(Self::parse(alias, target))
    }

    /// An environment from its alias and `SCHEME:TARGET`.
    pub fn parse(alias: &str, spec: &str) -> crate::Result<Environment> {
        let bad = |m: String| crate::QuarbError::parse(m);
        if !is_alias(alias) {
            return Err(bad(format!(
                "an environment's alias is a word ('{alias}' given): write 'ALIAS=SCHEME:TARGET'"
            )));
        }
        let (scheme, target) = spec.split_once(':').unwrap_or((spec, ""));
        let (target, _options) = target.split_once('?').unwrap_or((target, ""));
        match scheme {
            "exec" => {
                if target.is_empty() {
                    return Err(bad(format!(
                        "'{alias}=exec:' names no target: a directory of programs or one \
                         program ('{alias}=exec:~/go/bin')"
                    )));
                }
                let expanded = expand_home(target);
                if !std::path::Path::new(&expanded).exists() {
                    return Err(bad(format!(
                        "'{alias}=exec:{target}': no such directory or program"
                    )));
                }
                Ok(Environment {
                    alias: alias.to_string(),
                    kind: EnvKind::Exec,
                    target: expanded,
                })
            }
            "shell" => {
                if !target.is_empty() {
                    return Err(bad(format!(
                        "'{alias}=shell:' takes no target: it is the user's shell ('{target}' given)"
                    )));
                }
                Ok(Environment {
                    alias: alias.to_string(),
                    kind: EnvKind::Shell,
                    target: String::new(),
                })
            }
            "python" => {
                let module = |target: String| {
                    Ok(Environment {
                        alias: alias.to_string(),
                        kind: EnvKind::Python,
                        target,
                    })
                };
                let forms = format!(
                    "a module file ('{alias}=python:./helpers.py') or an import path \
                     ('{alias}=python:pkg.helpers')"
                );
                if target.is_empty() {
                    return Err(bad(format!(
                        "'{alias}=python:' names no module: mount {forms}; an interpreter \
                         alone is no target"
                    )));
                }
                let expanded = expand_home(target);
                if expanded.ends_with(".py") {
                    if !std::path::Path::new(&expanded).is_file() {
                        return Err(bad(format!(
                            "'{alias}=python:{target}': no such module file"
                        )));
                    }
                    return module(expanded);
                }
                if is_import_path(&expanded) {
                    return module(expanded);
                }
                Err(bad(format!(
                    "'{alias}=python:{target}' names no module: an interpreter alone is no \
                     target; mount {forms}"
                )))
            }
            other => Err(bad(format!("'{other}:' is not an environment kind"))),
        }
    }

    /// Whether the command `name` is one the environment can be
    /// asked for, where that is known before anything runs: a
    /// directory of programs has the program or does not. (An
    /// unknown program of an `exec:` mount was refused when its
    /// command was reached, after the commands before it had run:
    /// `| u:touch(f) | u:nosuchprogram` left the file behind. The
    /// review of 2026-11-26, A17.)
    pub(crate) fn known(&self, name: &str) -> crate::Result<()> {
        match self.kind {
            EnvKind::Exec => self.resolve(name).map(|_| ()),
            _ => Ok(()),
        }
    }

    /// The program the command `name` denotes, or the refusal that
    /// names the environment.
    fn resolve(&self, name: &str) -> crate::Result<Program> {
        match self.kind {
            EnvKind::Exec => {
                let path = std::path::Path::new(&self.target);
                if path.is_dir() {
                    let p = path.join(name);
                    if p.is_file() {
                        return Ok(Program::Path(p));
                    }
                    Err(crate::QuarbError::refused(format!(
                        "environment '{}' has no command '{name}' (exec:{})",
                        self.alias, self.target
                    )))
                } else if path
                    .file_name()
                    .is_some_and(|f| f.to_string_lossy() == name)
                    || path
                        .file_stem()
                        .is_some_and(|f| f.to_string_lossy() == name)
                {
                    Ok(Program::Path(path.to_path_buf()))
                } else {
                    Err(crate::QuarbError::refused(format!(
                        "environment '{}' has one command, '{}' (exec:{}), not '{name}'",
                        self.alias,
                        path.file_stem()
                            .map(|f| f.to_string_lossy())
                            .unwrap_or_default(),
                        self.target
                    )))
                }
            }
            EnvKind::Shell => Ok(Program::ShellWord(name.to_string())),
            // Bound by the host as a command library under the
            // alias, which the pipeline reaches before any
            // environment; a call landing here runs on a host that
            // did not bind it.
            EnvKind::Python => Err(crate::QuarbError::refused(format!(
                "environment '{}' (python:{}) needs a host built with the python feature \
                 (cargo install qua --features python); this one binds no Python module",
                self.alias, self.target
            ))),
        }
    }

    /// The argument words a call translates to: operands first as
    /// their text, then — on the callee's side first — the options
    /// in shell form (`--name=value`, `-x value`), the void option
    /// onto nothing. The operands come evaluated: this is the text
    /// side of the translation.
    pub fn argv(operands: &[String], options: &[(String, Option<String>)]) -> Vec<String> {
        let mut words = Vec::new();
        for (name, value) in options {
            match value {
                Some(v) if name.starts_with("--") => words.push(format!("{name}={v}")),
                Some(v) => {
                    words.push(name.clone());
                    words.push(v.clone());
                }
                None => words.push(name.clone()),
            }
        }
        words.extend(operands.iter().cloned());
        words
    }

    /// Run the command once with `argv` and `stdin`, giving stdout.
    /// An unknown name is a resolution failure (127 from the shell
    /// counts as one); a nonzero exit is a failed call. Standard
    /// error passes through.
    pub fn call(&self, name: &str, argv: &[String], stdin: &str) -> Result<String, CallFailure> {
        let program = self
            .resolve(name)
            .map_err(|e| CallFailure::Unknown(e.to_string()))?;
        let mut command = match &program {
            Program::Path(p) => {
                let mut c = std::process::Command::new(p);
                c.args(argv);
                c
            }
            Program::ShellWord(word) => {
                let shell = std::env::var("SHELL").unwrap_or_else(|_| "sh".to_string());
                let mut c = std::process::Command::new(shell);
                // `"$0" "$@"`: the word is the command the shell
                // resolves (a function exported through the
                // environment, an alias, a program on the path), the
                // argv its words, never re-parsed as a command line.
                c.arg("-c").arg("\"$0\" \"$@\"").arg(word).args(argv);
                c
            }
        };
        let mut child = command
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| {
                CallFailure::Unknown(format!(
                    "environment '{}': cannot run '{name}': {e}",
                    self.alias
                ))
            })?;
        if let Some(pipe) = child.stdin.take() {
            let mut text = stdin.to_string();
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            feed_stdin(pipe, text);
        }
        let out = child.wait_with_output().map_err(|e| {
            CallFailure::Failed(format!(
                "environment '{}': '{name}' did not finish: {e}",
                self.alias
            ))
        })?;
        if out.status.code() == Some(127) && matches!(program, Program::ShellWord(_)) {
            return Err(CallFailure::Unknown(format!(
                "environment '{}' has no command '{name}' (shell: command not found)",
                self.alias
            )));
        }
        if !out.status.success() {
            return Err(CallFailure::Failed(format!(
                "environment '{}': '{name}' failed ({})",
                self.alias, out.status
            )));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
}

/// Why a call gave nothing back: the name resolved to nothing (a
/// refusal wherever it stands), or the call failed (null after the
/// plain pipe, a refusal after the aggregation pipe).
#[derive(Debug, Clone)]
pub enum CallFailure {
    Unknown(String),
    Failed(String),
}

impl CallFailure {
    pub fn message(&self) -> &str {
        match self {
            CallFailure::Unknown(m) | CallFailure::Failed(m) => m,
        }
    }
}

/// Feed `text` to a child's standard input from a thread of its
/// own, so the parent drains the child's output meanwhile (a child
/// that echoes more than a pipe buffer would otherwise deadlock),
/// and the thread drops the pipe at the end, giving the child EOF.
/// A child that stops reading early (`head`, a program that fails)
/// closes the pipe under the writer: with SIGPIPE blocked on this
/// thread the write fails with EPIPE and the thread ends, where the
/// default disposition a Unix filter host restores (qua's, for its
/// own stdout) would kill the whole process silently.
pub(crate) fn feed_stdin(mut pipe: std::process::ChildStdin, text: String) {
    use std::io::Write;
    std::thread::spawn(move || {
        #[cfg(unix)]
        unsafe {
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            libc::sigaddset(&mut set, libc::SIGPIPE);
            libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        }
        let _ = pipe.write_all(text.as_bytes());
    });
}

/// Run `write`, a write to a child's standard input, with SIGPIPE
/// blocked on this thread, for a caller that writes and reads in
/// turn on its own thread (a served adapter's requests). A child
/// that has exited closes the pipe under the writer: the write then
/// fails with EPIPE, which the caller reads, where the default
/// disposition a Unix filter host restores (qua's, for its own
/// stdout) killed the whole process, exit 141 and not a word. The
/// signal the write raised is taken off this thread before the mask
/// is put back, or it would be delivered then. The mask is the
/// thread's own: no other thread's writes are touched, and the
/// host's stdout still ends the run quietly under `| head`.
pub fn sigpipe_blocked<T>(write: impl FnOnce() -> std::io::Result<T>) -> std::io::Result<T> {
    #[cfg(unix)]
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGPIPE);
        let mut before: libc::sigset_t = std::mem::zeroed();
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, &mut before);
        let was_pending = sigpipe_pending();
        let result = write();
        // only the signal this write raised is taken: one that was
        // pending before the call is left to whoever blocked it
        if !was_pending && sigpipe_pending() {
            let mut taken: libc::c_int = 0;
            libc::sigwait(&set, &mut taken);
        }
        libc::pthread_sigmask(libc::SIG_SETMASK, &before, std::ptr::null_mut());
        result
    }
    #[cfg(not(unix))]
    write()
}

/// Whether a SIGPIPE is pending on this thread.
#[cfg(unix)]
fn sigpipe_pending() -> bool {
    unsafe {
        let mut pending: libc::sigset_t = std::mem::zeroed();
        libc::sigpending(&mut pending);
        libc::sigismember(&pending, libc::SIGPIPE) == 1
    }
}

/// What a name resolved to.
enum Program {
    Path(std::path::PathBuf),
    ShellWord(String),
}

/// An alias: a letter or `_`, then letters, digits, `_`, `-`.
fn is_alias(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| c.is_alphanumeric() || c == '_' || c == '-')
}

/// An import path: identifiers joined by dots (`helpers`,
/// `pkg.helpers`). A path with a slash, or a name that reads as an
/// interpreter (`python3`), is none: an interpreter alone is no
/// target.
fn is_import_path(s: &str) -> bool {
    !s.contains('/')
        && !s.is_empty()
        && s.split('.').all(|seg| {
            let mut chars = seg.chars();
            chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
                && chars.all(|c| c.is_alphanumeric() || c == '_')
        })
        && !s
            .rsplit('.')
            .next()
            .is_some_and(|last| last.starts_with("python") || last == "py")
}

fn expand_home(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("~/")
        && let Ok(home) = std::env::var("HOME")
    {
        return format!("{home}/{rest}");
    }
    path.to_string()
}

/// A call's options as the text side of translation sees them:
/// the name as written and the value's text, literal options only
/// (expression values are evaluated by the caller and substituted
/// before this point).
pub fn literal_options(call: &FnCall) -> Vec<(String, Option<String>)> {
    call.args
        .iter()
        .filter_map(|a| match a {
            Arg::Opt { name, value } => Some((
                name.clone(),
                value.as_ref().map(|v| match v {
                    crate::syntax::ast::Operand::Lit(l) => l.to_string(),
                    other => crate::syntax::unparse::operand_text(other),
                }),
            )),
            _ => None,
        })
        .collect()
}

/// The text one value takes where it reaches a text environment's
/// program, on its standard input after either pipe or as one of
/// its argument words (the user's ruling of 2026-11-28, relayed by
/// lang: "OK, JSON into shell tools by default for record, list, or
/// table"): a scalar as its text, a record, a list or a table as its
/// JSON on one line, a table as the rows `| json` prints for it.
/// (A table was handed in Quarb's own notation, `#(@(title; pages);
/// %("Anna Karenina"; 474); …)`, and so was a record or a list given as an
/// operand.)
pub fn line_of(v: &Value) -> String {
    match v {
        Value::Record(_) | Value::List(_) | Value::Table(_) => v.to_json(),
        other => other.to_string(),
    }
}
