#![cfg_attr(verus_keep_ghost, feature(proc_macro_hygiene))]
#[cfg(not(verus_keep_ghost))]
mod command;
#[cfg(not(verus_keep_ghost))]
mod input;
mod policy;

#[cfg(not(verus_keep_ghost))]
fn main() -> std::process::ExitCode {
    match command::run() {
        Ok(code) => std::process::ExitCode::from(code),
        Err(error) => {
            eprintln!("StrataLint worktree preparation: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
