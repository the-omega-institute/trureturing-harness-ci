use std::{env, process};

fn main() {
    let mut args = env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new("selftest")) || args.next().is_some() {
        eprintln!("USAGE: StrataLint selftest");
        process::exit(2);
    }
    process::exit(trureturing_ci_detect::selftest::run());
}
