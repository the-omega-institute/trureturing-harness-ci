use std::{
    env,
    ffi::OsString,
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

fn run(mut args: impl Iterator<Item = OsString>, mut diagnostics: impl Write) -> ExitCode {
    let (Some(output), None) = (args.next(), args.next()) else {
        let _ = writeln!(diagnostics, "usage: package-cache-contracts OUTPUT");
        return ExitCode::from(2);
    };
    match package_cache_contracts::build(Path::new(&output)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(diagnostics, "package-cache-contracts: {error}");
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    run(env::args_os().skip(1), io::stderr().lock())
}

#[cfg(test)]
#[path = "../tests/cli.rs"]
mod tests;
