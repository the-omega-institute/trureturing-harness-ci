use std::{env, io, process::ExitCode};

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os()
        .skip(1)
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    trureturing_trx_evidence::run(&args, &mut io::stdout().lock(), &mut io::stderr().lock()).into()
}
