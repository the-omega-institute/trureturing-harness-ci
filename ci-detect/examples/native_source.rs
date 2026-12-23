//! Local qualification driver for the source prerequisite in isolation.
use std::{env, io, process::ExitCode};
use trureturing_ci_detect::source_entry::check_source;

fn run() -> io::Result<u8> {
    let mut args = env::args_os().skip(1);
    let command = args.next();
    let options: Vec<_> = if command.as_deref() == Some("check-source".as_ref()) {
        args.collect()
    } else {
        vec![]
    };
    let managed = env::current_exe()?.with_file_name("managed");
    let result = check_source(&env::current_dir()?, &managed, &options);
    Ok(result.write_console() as u8)
}
fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            use std::io::Write;
            let _ = writeln!(io::stderr().lock(), "INFRASTRUCTURE_FAILURE {e}");
            ExitCode::from(2)
        }
    }
}
