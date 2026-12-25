//! Rust process double for the external #66 selector. The caller owns the
//! temporary working directory and checks the captured request after every call.
use std::{env, fs, io, process::ExitCode};

fn main() -> ExitCode {
    let mut request = fs::File::create_new("request").unwrap();
    io::copy(&mut io::stdin().lock(), &mut request).unwrap();
    let rule = fs::read_to_string("rule").unwrap();
    assert_eq!(
        env::args().skip(1).collect::<Vec<_>>(),
        ["registered-check-materials", rule.as_str()]
    );
    print!("{}", fs::read_to_string("stdout").unwrap());
    eprint!("{}", fs::read_to_string("stderr").unwrap());
    ExitCode::from(fs::read_to_string("code").unwrap().parse::<u8>().unwrap())
}
