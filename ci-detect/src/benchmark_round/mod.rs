#![cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]

mod historical;
mod inputs;
mod json;
mod policy;
mod request;
#[cfg(target_os = "linux")]
mod service;
mod smoke;
mod trial;
mod workspace;

#[cfg(target_os = "linux")]
mod linux;

use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::Command,
};
use trureturing_ci_detect::Result;

const COMPONENT: &str = "trureturing-benchmark-round";
const SOURCE: Option<&str> = option_env!("TRURETURING_BENCHMARK_SOURCE");
#[cfg(target_os = "linux")]
const LAUNCHER_SHA: Option<&str> = option_env!("TRURETURING_BENCHMARK_LAUNCHER_SHA");
const REPORT: &str = "scoped-lean-report.json";
const LOCK: &str = "Meta/tools-release.json";
const HISTORICAL_SHA: &str = "a2d75f29ea362eb61e56ac2d3fc2c39ba13e1953";
const SCENARIOS: [&str; 4] = ["local", "remote", "partial", "cold"];
const CONFIGS: [(&str, usize); 3] = [("lake", 1), ("direct", 1), ("direct", 2)];

const USAGE: &str = "usage:
  trureturing-benchmark-round identity
  trureturing-benchmark-round service {probe|qualify|start|stop|test-attachment|measure|measure-native} [ARG ...]
  trureturing-benchmark-round check-smoke {original|paired} EVIDENCE
  trureturing-benchmark-round reviewed-round --area DIR --scope 218|219|373 --repeat 0..4 --evidence DIR [--local-only] [--cgroup-parent DIR]
  trureturing-benchmark-round round --area DIR --scope 218|219|373 --repeat 0..4 --evidence DIR [--local-only] [--cgroup-parent DIR]
  trureturing-benchmark-round request --area DIR --output DIR --scenario local|remote|partial|cold";

#[derive(Serialize)]
struct Issuer {
    component: &'static str,
    source_sha: &'static str,
}

fn identity() -> Result<Issuer> {
    let source_sha = SOURCE.ok_or("benchmark issuer was built without its source commit")?;
    require(hex(source_sha, 40), "invalid embedded issuer commit")?;
    require(
        source_sha != HISTORICAL_SHA,
        "issuer must be the CI package",
    )?;
    Ok(Issuer {
        component: COMPONENT,
        source_sha,
    })
}

fn require(condition: bool, message: impl Into<String>) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(message.into().into())
    }
}

fn hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn absent(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(error.into()),
    }
}

fn read<T: DeserializeOwned>(path: &Path) -> Result<T> {
    json::object(&fs::read(path)?).map_err(|error| format!("{}: {error}", path.display()).into())
}

fn write_new(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut staged =
        tempfile::NamedTempFile::new_in(path.parent().ok_or("missing output directory")?)?;
    serde_json::to_writer(staged.as_file_mut(), value)?;
    staged.write_all(b"\n")?;
    staged.persist_noclobber(path)?;
    Ok(())
}

fn digest(path: &Path) -> Result<String> {
    let mut sha = Sha256::new();
    let mut file = File::open(path)?;
    let mut buffer = [0; 65536];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            return Ok(sha
                .finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect());
        }
        sha.update(&buffer[..count]);
    }
}

fn digest_bytes(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn checked(command: &mut Command) -> Result<()> {
    let status = command.status()?;
    require(
        status.success(),
        format!("{command:?} exited with {status}"),
    )
}

fn output(command: &mut Command) -> Result<Vec<u8>> {
    let result = command.stderr(std::process::Stdio::inherit()).output()?;
    require(
        result.status.success(),
        format!("{command:?} exited with {}", result.status),
    )?;
    Ok(result.stdout)
}

fn program(name: &str) -> Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path = PathBuf::from(env::var_os(name).ok_or_else(|| format!("missing {name}"))?);
    require(
        path.is_absolute()
            && fs::metadata(&path)
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0),
        format!("missing installed program {name}"),
    )?;
    Ok(path)
}

fn scenario(name: &str) -> Result<usize> {
    SCENARIOS
        .iter()
        .position(|candidate| *candidate == name)
        .ok_or_else(|| "unknown scenario".into())
}

struct Flags {
    values: BTreeMap<String, OsString>,
    local_only: bool,
}

impl Flags {
    fn parse(
        args: impl Iterator<Item = OsString>,
        permitted: &[&str],
        local: bool,
    ) -> Result<Self> {
        let mut args = args;
        let mut values = BTreeMap::new();
        let mut local_only = false;
        while let Some(flag) = args.next() {
            let flag = flag.into_string().map_err(|_| USAGE)?;
            if local && flag == "--local-only" && !local_only {
                local_only = true;
            } else {
                require(permitted.contains(&flag.as_str()), USAGE)?;
                let value = args.next().filter(|arg| !arg.is_empty()).ok_or(USAGE)?;
                require(values.insert(flag, value).is_none(), USAGE)?;
            }
        }
        Ok(Self { values, local_only })
    }

    fn value(&self, name: &str) -> Result<&OsString> {
        self.values
            .get(name)
            .ok_or_else(|| format!("missing {name}\n{USAGE}").into())
    }

    fn text(&self, name: &str) -> Result<&str> {
        self.value(name)?
            .to_str()
            .ok_or_else(|| format!("invalid {name}").into())
    }

    fn directory(&self, name: &str) -> Result<PathBuf> {
        let path = fs::canonicalize(self.value(name)?)?;
        require(path.is_dir(), format!("{name} must be a directory"))?;
        Ok(path)
    }
}

fn historical_failure(error: Box<dyn std::error::Error>) -> ! {
    if let Some(status) = error.downcast_ref::<historical::LibraryExit>() {
        std::process::exit(status.0);
    }
    eprintln!("{error}");
    std::process::exit(1);
}

pub(super) fn run() -> Result<()> {
    let mut args = env::args_os().skip(1);
    match args.next().as_deref().and_then(|value| value.to_str()) {
        Some("--help" | "-h") if args.next().is_none() => println!("{USAGE}"),
        Some("identity") if args.next().is_none() => {
            println!("{}", serde_json::to_string(&identity()?)?);
        }
        Some(
            operation @ ("historical-plan" | "historical-seed" | "historical-request"
            | "historical-round"),
        ) => {
            // Both archived drivers import the checkout's libraries before
            // parsing arguments or touching the historical state.
            let mut archive = match historical::Archive::open() {
                Ok(archive) => archive,
                Err(error) => historical_failure(error),
            };
            let result = if operation == "historical-request" {
                historical::request(args, &mut archive)
            } else if operation == "historical-round" {
                let flags = Flags::parse(
                    args,
                    &[
                        "--area",
                        "--scope",
                        "--repeat",
                        "--evidence",
                        "--protocol",
                        "--cgroup-parent",
                    ],
                    true,
                )?;
                historical::round(&flags, &mut archive)
            } else {
                let flags = Flags::parse(args, &["--area", "--scope"], false)?;
                let scope = inputs::Scope::select(flags.text("--scope")?.parse()?)?;
                let area = Path::new(flags.value("--area")?);
                if operation == "historical-plan" {
                    historical::plan(area, &scope)
                } else {
                    historical::seed(area, &scope, &mut archive)
                }
            };
            drop(archive);
            if let Err(error) = result {
                historical_failure(error);
            }
        }
        Some("check-smoke") => {
            let mode = args.next().ok_or(USAGE)?;
            require(mode == "original" || mode == "paired", USAGE)?;
            let area = args.next().ok_or(USAGE)?;
            require(args.next().is_none(), USAGE)?;
            smoke::check(Path::new(&area), mode == "original")?;
        }
        #[cfg(target_os = "linux")]
        Some("service") => service::run(args.collect())?,
        Some(operation @ ("request" | "reviewed-request" | "reviewed-local-request")) => {
            identity()?;
            let flags = Flags::parse(args, &["--area", "--output", "--scenario"], false)?;
            let scenario = scenario(flags.text("--scenario")?)?;
            require(
                operation != "reviewed-local-request" || scenario == 0,
                "invalid reviewed local request",
            )?;
            let execute = if operation == "request" {
                request::run
            } else {
                request::reviewed
            };
            execute(
                &env::current_dir()?,
                &flags.directory("--area")?,
                &flags.directory("--output")?,
                scenario,
            )?;
        }
        Some(operation @ ("round" | "reviewed-round")) => {
            let flags = Flags::parse(
                args,
                &[
                    "--area",
                    "--scope",
                    "--repeat",
                    "--evidence",
                    "--cgroup-parent",
                ],
                true,
            )?;
            trial::round(flags, identity()?, operation == "reviewed-round")?;
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}
