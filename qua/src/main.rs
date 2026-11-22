//! The `qua` program: the command itself (`qua::cli_main`). The
//! `quarb-full` wheel does not carry this program: there `qua` is a
//! console script whose Python loads the engine as an extension
//! module (the crate `quarb-full-py`, which runs the same command
//! through `qua::cli_main_hosted`).

fn main() -> anyhow::Result<()> {
    qua::cli_main()
}
