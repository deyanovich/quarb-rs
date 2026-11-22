//! The complete `qua` command as a module of the Python that runs
//! it: what `pip install quarb-full` installs (ruling 2026-11-21).
//!
//! The wheel's `qua` is a console script. Its Python imports this
//! module and calls [`run`] with the arguments; the engine is the
//! `qua` crate's, the same code the native program runs
//! (`qua::cli_main_hosted`). Until 0.73 the wheel carried the native
//! program, which embeds an interpreter and so needs the
//! interpreter's shared library on the loader's path: a fresh Debian
//! or Ubuntu has no such file, and a uv-managed Python and a conda
//! environment keep it where the loader does not look, so `qua` did
//! not start there. A module the interpreter loads needs none, runs
//! in the installation it was installed into, whose packages are the
//! command libraries' (`np:`, `pd:`, `sp:`, `sklearn:`, `morph:`),
//! and is one build for every Python from 3.8 on (the stable ABI).
//! The cost is the interpreter's start on every call.

use pyo3::prelude::*;
use std::ffi::OsString;
use std::path::PathBuf;

/// Run the command and answer its exit status. `args` are the
/// arguments as a program sees them, the command's name first;
/// `relaunch` is what starts the command again (the interpreter and
/// `-m quarb_full`), which the resident session does; `identity` is
/// this module's file, by which a session tells two builds apart.
#[pyfunction]
#[pyo3(signature = (args, relaunch, identity=None))]
fn run(
    py: Python<'_>,
    args: Vec<OsString>,
    relaunch: Vec<OsString>,
    identity: Option<PathBuf>,
) -> i32 {
    // The interpreter is the installation's own: its path has the
    // packages, and nothing is searched for.
    quarb_pyvalue::foreign::interpreter_is_the_hosts();
    // The interpreter's lock is given up for the run. The command
    // libraries take it when they call into Python, on whatever
    // thread the engine evaluates; held here, a library called from
    // another thread would wait for it without end.
    py.detach(|| {
        qua::cli_main_hosted(qua::Invocation {
            args,
            relaunch,
            identity,
        })
    })
}

#[pymodule]
fn _qua(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    m.add_function(wrap_pyfunction!(run, m)?)?;
    Ok(())
}
