use std::{
    env,
    io::Write,
    path::Path,
    process::{Command, ExitCode, Stdio},
};
use trureturing_solution_filemap::{
    Git, Result, dispatch, fixture, forbidden, identity, inventory::snapshot,
};

struct Checkout;
impl Git for Checkout {
    fn read(&self, args: &[&str]) -> Result<Vec<u8>> {
        let out = Command::new("git")
            .args(args)
            .stderr(Stdio::inherit())
            .output()?;
        if !out.status.success() {
            return Err(format!("git {} exited with {}", args[0], out.status).into());
        }
        Ok(out.stdout)
    }

    fn apply(&self, patch: &[u8]) -> Result<()> {
        let mut cmd = Command::new("git")
            .args(["apply", "--whitespace=error", "-"])
            .stdin(Stdio::piped())
            .spawn()?;
        let sent = cmd
            .stdin
            .take()
            .ok_or("missing patch input")?
            .write_all(patch);
        let status = cmd.wait()?;
        sent?;
        if !status.success() {
            return Err(format!("private FILEMAP pairing failed with {status}").into());
        }
        Ok(())
    }
}

fn observe(root: &Path, host: &str, revision: &str) -> Result<[u8; 32]> {
    identity(root, &Checkout, host, revision)?;
    fixture::check(root, &Checkout)?;
    snapshot(root, &Checkout)
}

fn run(host: &str, revision: &str) -> Result<u8> {
    for (name, _) in env::vars_os() {
        if name.to_str().is_some_and(forbidden) {
            return Err(format!("unexpected inherited variable {name:?}").into());
        }
    }
    let root = env::current_dir()?.canonicalize()?;
    identity(&root, &Checkout, host, revision)?;
    fixture::prepare(&root, &Checkout, revision)?;
    dispatch(
        &root,
        || observe(&root, host, revision),
        Command::output,
        Command::status,
    )
}

fn main() -> Result<ExitCode> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [host, revision] = args.as_slice() else {
        return Err("expected the host and pinned test source commits".into());
    };
    Ok(ExitCode::from(run(host, revision)?))
}
