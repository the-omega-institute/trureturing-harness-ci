//! Bind the historical checkout's own library objects. They have no CLI and
//! must survive from checkout_targets through both independent pack calls.
use super::{Command, Result, Stdio, interpreter};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    io::{BufRead, BufReader, Write},
    net::Shutdown,
    os::{fd::OwnedFd, unix::net::UnixStream},
    process::Child,
};

// Only fixed library calls and wire conversion belong here. All inputs are
// JSON data, never source. Leave stdout and stderr to the historical tools.
const BINDINGS: &str = r#"
import json, shutil, socket, sys
from pathlib import Path
root = Path.cwd()
tools = root / 'tools'
sys.path[:0] = [str(tools / 'scripts/worktree'), str(tools / 'scripts/workflow'), str(tools / 'lean-inspector')]
import ci_pr_lean
import lean_module_cache as cache
import native
import publication as public
from lean_module_shards import report_paths
state = native.state(root)
wire = socket.socket(fileno=0)
def reply(value):
    wire.sendall(json.dumps(value).encode() + b'\n')
reply(None)
for line in wire.makefile('rb'):
    method, args = json.loads(line)
    if method == 'production_origin':
        reply(public.production_origin(root, Path(args)))
    elif method == 'checkout_targets':
        modules, targets = cache.checkout_targets(root, kind='report', requested=args)
        reply({name: str(module.build) for name, module in modules.items()})
    elif method == 'copy2':
        for source, destination in args:
            shutil.copy2(Path(source), Path(destination))
        reply(None)
    elif method == 'copytree':
        reply(str(shutil.copytree(*map(Path, args))))
    elif method == 'rmtree':
        reply(shutil.rmtree(Path(args)))
    elif method == 'pack_shard':
        members, output = args
        fingerprint = cache.shard_fingerprint(cache.publication_mathlib(root)[0], targets, members, 'report')
        descriptor = cache.pack_shard(root, modules, members, Path(output), fingerprint, kind='report')
        reply([cache.SCHEMA, descriptor, {n: targets[n]['key'] for n in members}])
    else:
        raise KeyError(method)
"#;

pub(in super::super) struct Archive {
    child: Child,
    wire: BufReader<UnixStream>,
}

impl Archive {
    fn interpreter() -> Command {
        // The host invokes both historical drivers with python3 -B, even
        // before the checkout has passed its pin checks.
        let mut command = Command::new(interpreter());
        command.arg("-B");
        command
    }

    pub(in super::super) fn open() -> Result<Self> {
        let (parent, child) = UnixStream::pair()?;
        let child = Self::interpreter()
            .args(["-c", BINDINGS])
            .stdin(Stdio::from(OwnedFd::from(child)))
            .spawn()?;
        let mut archive = Self {
            child,
            wire: BufReader::new(parent),
        };
        archive.receive::<()>()?;
        Ok(archive)
    }

    fn receive<T: DeserializeOwned>(&mut self) -> Result<T> {
        let mut line = Vec::new();
        if self.wire.read_until(b'\n', &mut line)? == 0 {
            // A library exception has already printed its diagnostic to stderr.
            let status = self.child.wait()?;
            std::process::exit(status.code().filter(|&code| code != 0).unwrap_or(1));
        }
        Ok(serde_json::from_slice(&line)?)
    }

    pub(super) fn call<T: DeserializeOwned>(
        &mut self,
        method: &str,
        args: impl Serialize,
    ) -> Result<T> {
        let mut data = serde_json::to_vec(&(method, args))?;
        data.push(b'\n');
        self.wire.get_mut().write_all(&data)?;
        self.receive()
    }
}

impl Drop for Archive {
    fn drop(&mut self) {
        let _ = self.wire.get_mut().shutdown(Shutdown::Write);
        let _ = self.child.wait();
    }
}

#[cfg(test)]
#[test]
fn importing_a_checkout_module_does_not_write_bytecode() -> Result<()> {
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("ci_pr_lean.py"), b"")?;
    let status = Archive::interpreter()
        .env_remove("PYTHONDONTWRITEBYTECODE")
        .env_remove("PYTHONPYCACHEPREFIX")
        .env_remove("PYTHONSAFEPATH")
        .current_dir(dir.path())
        .args(["-m", "ci_pr_lean"])
        .status()?;
    assert!(status.success());
    assert!(!dir.path().join("__pycache__").exists());
    Ok(())
}
