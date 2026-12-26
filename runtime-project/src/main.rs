//! Standalone Runtime selector.
#![forbid(unsafe_code)]
mod cases;
mod entry;
#[path = "../../repository-configuration-project/src/filter.rs"]
mod filter;
mod policy;
mod report;
mod runner;
fn child_command(file: &str) -> std::process::Command {
    std::process::Command::new(file)
}

fn main() -> std::process::ExitCode {
    entry::run()
}
