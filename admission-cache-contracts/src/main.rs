use std::{env, path::Path, process::ExitCode};

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let (Some(output), None) = (args.next(), args.next()) else {
        eprintln!("usage: package-cache-contracts OUTPUT");
        return ExitCode::from(2);
    };
    match package_cache_contracts::build(Path::new(&output)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("package-cache-contracts: {error}");
            ExitCode::FAILURE
        }
    }
}
