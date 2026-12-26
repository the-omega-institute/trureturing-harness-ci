//! Full working-tree SL-030 preflight built by the scanner author.
use std::{env, path::Path, process::ExitCode};
use trureturing_ci_detect::source_entry::scoped::scan_candidate_surface;

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [tree] = args.as_slice() else {
        eprintln!("usage: trureturing-judge-surface-engine TREE");
        return ExitCode::from(64);
    };
    match scan_candidate_surface(Path::new(tree)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("sl030-real-surface: {error}");
            ExitCode::FAILURE
        }
    }
}
