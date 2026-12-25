use std::{env, path::PathBuf};

fn main() -> trureturing_selftest::Result<()> {
    let output = PathBuf::from(env::args_os().nth(1).ok_or("expected an output archive")?);
    let binary = env::current_exe()?.with_file_name("trureturing-admission");
    trureturing_selftest::package(&binary, &output)
}
