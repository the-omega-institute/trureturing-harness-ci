use std::io::{self, Read, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let file = match args.as_slice() {
        ["api", "repos/the-omega-institute/trureturing/issues/7"] => "issue",
        [
            "api",
            "repos/the-omega-institute/trureturing/issues/7/comments",
            "--paginate",
            "--slurp",
        ] => "pages",
        ["api", "repos/the-omega-institute/trureturing/issues/9"] => "evidence",
        _ => {
            eprintln!("unexpected gh arguments {args:?}");
            return ExitCode::from(3);
        }
    };
    assert_eq!(io::stdin().read(&mut [0]).unwrap(), 0);
    match std::fs::read(file) {
        Ok(response) => {
            io::stdout().write_all(&response).unwrap();
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("{file} unavailable ({err})");
            ExitCode::from(7)
        }
    }
}
