//! Capture the snapshot link request in the caller's managed directory.
use std::{
    env, fs,
    io::{self, Write},
    os::unix::ffi::OsStrExt,
    path::PathBuf,
    process::ExitCode,
};

fn main() -> io::Result<ExitCode> {
    let mut args = env::args();
    let checker = PathBuf::from(args.next().unwrap());
    if checker.file_name().unwrap() == "readlink" {
        let name = PathBuf::from(args.next().unwrap());
        assert!(args.next().is_none());
        assert!(name.is_absolute() && name.starts_with(env::current_dir()?));
        let target = fs::read_link(name)?;
        let mut out = io::stdout().lock();
        out.write_all(target.as_os_str().as_bytes())?;
        out.write_all(b"\n")?;
        return Ok(ExitCode::SUCCESS);
    }
    assert_eq!(checker.file_name().unwrap(), "trureturing-ci-check");
    assert_eq!(args.collect::<Vec<_>>(), ["filemap-snapshot-links"]);
    let managed = checker.parent().unwrap().canonicalize()?;
    assert_eq!(env::current_dir()?.canonicalize()?, managed);

    let reply = fs::read_to_string("reply")?;
    let mut request = fs::File::create("request.json")?;
    assert!(io::copy(&mut io::stdin().lock(), &mut request)? > 0);
    match reply.trim_end_matches(['\r', '\n']) {
        "ok" => Ok(ExitCode::SUCCESS),
        "invalid" => {
            eprintln!("FILEMAP_SNAPSHOT_INVALID invalid snapshot");
            Ok(ExitCode::from(2))
        }
        "failure" => {
            eprintln!("checker failed");
            Ok(ExitCode::FAILURE)
        }
        _ => panic!("unexpected snapshot checker reply: {reply:?}"),
    }
}
