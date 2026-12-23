//! Record one SL-031 batch per invocation without resolving a real deposit executable.
use std::{env, fs, io, process::ExitCode};

fn main() -> ExitCode {
    assert_eq!(
        env::args().skip(1).collect::<Vec<_>>(),
        ["first-freeze-utility"]
    );
    let mut request = fs::File::create_new("request").unwrap();
    io::copy(&mut io::stdin().lock(), &mut request).unwrap();
    print!("{}", fs::read_to_string("stdout").unwrap());
    eprint!("{}", fs::read_to_string("stderr").unwrap());
    ExitCode::from(fs::read_to_string("code").unwrap().parse::<u8>().unwrap())
}
