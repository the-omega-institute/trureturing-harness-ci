use std::{env, process::exit};

fn main() {
    let mut args = env::args_os().skip(1);
    if !args.next().is_some_and(|arg| arg == "check-fast") || args.next().is_some() {
        eprintln!("USAGE: trureturing-admission check-fast");
        exit(2);
    }
    let code = trureturing_check_fast::run().unwrap_or_else(|error| {
        eprintln!("INFRASTRUCTURE_FAILURE check-fast: {error}");
        2
    });
    exit(code);
}
