mod policy;

use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Write,
    path::Path,
    process::{Command, ExitCode, Stdio},
};

type Failure = (u8, String);

fn quote(path: &str) -> String {
    format!("'{}'", path.replace('\'', "'\\''"))
}

fn checksum(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

struct Host {
    principal: String,
    service: String,
    chunk: usize,
}

impl Host {
    fn call(&self, command: &str) -> Option<String> {
        if command.len() > 8000 {
            return None;
        }
        let output = ["timeout", "gtimeout"].iter().find_map(|program| {
            Command::new(program)
                .args([
                    "60",
                    "nyxid",
                    "ssh",
                    "exec",
                    "--principal",
                    &self.principal,
                    &self.service,
                    command,
                ])
                .env_remove("NYXID_ACCESS_TOKEN")
                .env("LC_ALL", "C")
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .ok()
        })?;
        if !output.status.success() {
            return None;
        }
        Some(
            String::from_utf8(output.stdout)
                .ok()?
                .trim_end_matches(['\r', '\n'])
                .to_owned(),
        )
    }

    fn push(&self, src: &str, dst: &str) -> Result<String, Failure> {
        let data = fs::read(src)
            .ok()
            .filter(|v| !v.is_empty())
            .ok_or_else(|| (5, format!("PUSH_NO_SOURCE {src}")))?;
        let want = checksum(&data);
        let enc = STANDARD.encode(data);
        let target = quote(dst);
        let init = format!(
            "d=$(dirname {target}) && mkdir -p \"$d\" && test ! -d {target} && mktemp -d \"$d/.op-file.XXXXXXXXXX\""
        );
        let dir = self
            .call(&init)
            .filter(|d| valid_stage(d))
            .ok_or_else(|| (2, format!("PUSH_INIT_FAIL {dst}")))?;
        let stage = quote(&dir);
        let result = (|| {
            let mut i = 0;
            while i < enc.len() {
                let end = policy::next_offset(i, enc.len(), self.chunk);
                let cmd = format!("printf '%s' '{}' >> {stage}/data", &enc[i..end]);
                self.call(&cmd)
                    .ok_or_else(|| (3, format!("PUSH_CHUNK_FAIL at {i}")))?;
                i = end;
            }
            let verify = format!(
                "base64 -d < {stage}/data > {stage}/result && \
                 shasum -a 256 < {stage}/result | cut -d' ' -f1"
            );
            let got = self.call(&verify).unwrap_or_default();
            if !policy::verified(i == enc.len(), want == got) {
                return Err((4, format!("PUSH_SHA_MISMATCH want={want} got={got}")));
            }
            self.call(&format!("test ! -d {target} && mv {stage}/result {target}"))
                .ok_or_else(|| (4, format!("PUSH_COMMIT_FAIL {dst}")))?;
            Ok(format!("PUSH_OK {dst} {want}"))
        })();
        self.cleanup(&stage);
        result
    }

    fn cleanup(&self, stage: &str) {
        self.call(&format!(
            "rm -f {stage}/data {stage}/result && rmdir {stage}"
        ));
    }

    fn pull(&self, src: &str, dst: &str) -> Result<String, Failure> {
        let source = quote(src);
        let want = self
            .call(&format!("shasum -a 256 < {source} | cut -d' ' -f1"))
            .filter(|digest| digest.len() == 64 && digest.bytes().all(|c| c.is_ascii_hexdigit()))
            .ok_or_else(|| (2, format!("PULL_NO_SOURCE {src}")))?;
        let stage = self
            .call("mktemp -d /tmp/.op-file.XXXXXXXXXX")
            .filter(|d| valid_stage(d))
            .ok_or_else(|| (3, format!("PULL_B64_FAIL {src}")))?;
        let dir = quote(&stage);
        let result = (|| {
            let n = self
                .call(&format!(
                    "base64 < {source} | tr -d '\\n' > {dir}/data && wc -c < {dir}/data"
                ))
                .and_then(|s| s.trim().parse::<usize>().ok())
                .ok_or_else(|| (2, format!("PULL_NO_SIZE {src}")))?;
            let mut encoded = String::new();
            let mut i = 0;
            while i < n {
                let end = policy::next_offset(i, n, self.chunk);
                let chunk = self
                    .call(&format!("cut -c{}-{end} {dir}/data", i + 1))
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| (4, format!("PULL_CHUNK_EMPTY at {}", i + 1)))?;
                encoded.push_str(&chunk);
                i = end;
            }
            let data = STANDARD
                .decode(&encoded)
                .map_err(|_| (5, format!("PULL_SHA_MISMATCH want={want} got=invalid")))?;
            let got = checksum(&data);
            if !policy::verified(n == encoded.len(), got == want) {
                return Err((5, format!("PULL_SHA_MISMATCH want={want} got={got}")));
            }
            let parent = Path::new(dst)
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let mut file = tempfile::NamedTempFile::new_in(parent).map_err(write_failure)?;
            file.write_all(&data).map_err(write_failure)?;
            file.persist(dst).map_err(|e| write_failure(e.error))?;
            Ok(format!("PULL_OK {dst} {got}"))
        })();
        self.cleanup(&dir);
        result
    }
}

fn valid_stage(path: &str) -> bool {
    path.rsplit_once("/.op-file.").is_some_and(|(_, suffix)| {
        suffix.len() == 10 && suffix.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

fn write_failure(e: std::io::Error) -> Failure {
    (5, format!("PULL_WRITE_FAIL {e}"))
}

fn option(key: &str, fallback: &str) -> String {
    env::var(key)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| fallback.into())
}

fn main() -> ExitCode {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let [mode, src, dst] = args.as_slice() else {
        eprintln!("usage: trureturing-operator-transfer push|pull SOURCE DESTINATION");
        return ExitCode::FAILURE;
    };
    if src.is_empty() || dst.is_empty() || !matches!(mode.as_str(), "push" | "pull") {
        return ExitCode::FAILURE;
    }
    let push = mode == "push";
    let chunk = option("OP_TRANSFER_CHUNK", if push { "5000" } else { "6000" })
        .parse()
        .unwrap_or(0);
    let host = Host {
        principal: option("OP_SSH_PRINCIPAL", "mstudio1"),
        service: option("OP_SSH_SERVICE", "omega-m3-ssh"),
        chunk,
    };
    if !policy::valid_chunk(chunk)
        || host.principal.starts_with('-')
        || host.service.starts_with('-')
    {
        eprintln!("invalid transfer settings");
        return 2.into();
    }
    let dst_remote = if dst.starts_with('-') {
        format!("./{dst}")
    } else {
        dst.clone()
    };
    let outcome = if push {
        host.push(src, &dst_remote)
    } else {
        host.pull(src, dst)
    };
    let (status, line) = match outcome {
        Ok(message) => (0, message),
        Err(e) => e,
    };
    println!("{line}");
    status.into()
}
