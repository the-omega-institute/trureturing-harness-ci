use std::{
    env,
    io::{self, Write},
    process,
};

fn main() {
    let mut args = env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new("project-test")) {
        let _ = writeln!(
            io::stderr(),
            "USAGE: trureturing-admission project-test PROJECT [--filter FILTER]"
        );
        process::exit(2);
    }
    process::exit(
        trureturing_architecture_project::run_cli(&args.collect::<Vec<_>>()).unwrap_or_else(
            |error| {
                let _ = writeln!(io::stderr(), "INFRASTRUCTURE_FAILURE project-test: {error}");
                2
            },
        ),
    );
}
