mod capture;
mod inputs;
use std::{
    io::{self, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
};
use trureturing_admission as policy;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

use policy::{compilation_proof_matches, proof_rows_match};
use regex::Regex;
use std::{
    collections::BTreeSet,
    env, fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::LazyLock,
};

struct CompilerObservation {
    raw_exit: i32,
    diagnostics: String,
    source: Option<String>,
}

const CAP_PROJECT: &str = "tools/tests/CompileFailProof/CompileFailProof.csproj";
const BAN_PROJECT: &str = "tools/tests/BannedApiCompileFailProof/BannedApiCompileFailProof.csproj";
const BAN_LOCK: &str = "tools/tests/BannedApiCompileFailProof/packages.lock.json";

static CAPABILITY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"MissingCapability\.cs\(\d+,\d+\): error CS7036:[^\r\n]*\bmetaClear\b").unwrap()
});
static BANNED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"BannedApiViolations\.cs\((\d+),\d+\): error RS0030:").unwrap());

impl CompilerObservation {
    // A failed outer command forwards the observation itself. Encode
    // only the compiler results and source obtained by this invocation.
    fn write_observation(&self, pipe: &mut Vec<u8>, start: usize) -> Result<()> {
        let transcript = pipe.split_off(start);
        write!(pipe, "{{\"raw_exit\":{},\"transcript\":", self.raw_exit)?;
        serde_json::to_writer(&mut *pipe, std::str::from_utf8(&transcript)?)?;
        pipe.extend_from_slice(b",\"diagnostics\":");
        serde_json::to_writer(&mut *pipe, &self.diagnostics)?;
        pipe.extend_from_slice(b",\"source\":");
        serde_json::to_writer(&mut *pipe, &self.source)?;
        pipe.push(b'}');
        Ok(())
    }

    fn matches(&self, capability: bool) -> Result<bool> {
        let mut errors = self
            .diagnostics
            .lines()
            .filter(|line| line.contains(": error "));
        if capability {
            return Ok(compilation_proof_matches(
                self.raw_exit == 1,
                CAPABILITY.is_match(&self.diagnostics),
                errors.all(|line| CAPABILITY.is_match(line)),
                true,
            ));
        }
        let source = self
            .source
            .as_ref()
            .ok_or("missing compiler proof source")?;
        let expected: Vec<_> = source
            .split('\n')
            .enumerate()
            .filter_map(|(i, line)| line.contains("// banned-api-proof").then_some(i + 1))
            .collect();
        let actual = BANNED
            .captures_iter(&self.diagnostics)
            .map(|capture| capture[1].parse::<usize>())
            .collect::<std::result::Result<BTreeSet<_>, _>>()?;
        Ok(compilation_proof_matches(
            self.raw_exit == 1,
            !expected.is_empty(),
            errors.all(|line| line.contains(": error RS0030:")),
            proof_rows_match(&expected, &actual.into_iter().collect::<Vec<_>>()),
        ))
    }
}

fn fixture(
    root: &Path,
    installation: &Path,
    destination: &Path,
    capability: bool,
    interrupted: &AtomicUsize,
) -> Result<()> {
    let published = installation.join("compile-proof");
    let project = if capability { CAP_PROJECT } else { BAN_PROJECT };
    let fixture_source = if capability {
        "tools/tests/CompileFailProof/MissingCapability.cs"
    } else {
        BAN_SOURCE
    };
    let mut files = vec![
        "Directory.Build.props",
        "Directory.Packages.props",
        "global.json",
        "tools/tests/Directory.Build.props",
        "tools/Architecture/BannedSymbols.Determinism.txt",
        fixture_source,
        project,
        BAN_LOCK,
    ];
    if !capability {
        files.extend([
            "tools/Architecture/BannedSymbols.txt",
            "tools/Architecture/BannedSymbols.Guid.txt",
        ]);
    }
    // fs::copy can block opening a FIFO before it rejects the file type.
    // Submit one copy at a time. Only the caller creates directories, so
    // a blocked copy cannot recreate the project after cancellation.
    let (submit, jobs) = mpsc::channel::<(PathBuf, PathBuf)>();
    let (report, results) = mpsc::channel();
    let worker = std::thread::Builder::new().spawn(move || {
        for (source, target) in jobs {
            if report.send(fs::copy(source, target)).is_err() {
                break;
            }
        }
    })?;
    for logical in files {
        let local = root.join(logical);
        let source = if local.try_exists()? {
            local
        } else {
            published.join(logical)
        };
        let target = destination.join(logical);
        fs::create_dir_all(target.parent().unwrap())?;
        submit.send((source, target))?;
        inputs::wait(&results, interrupted)??;
    }
    drop(submit);
    worker.join().map_err(|_| "fixture copy panicked")?;
    if capability {
        // The Engine's released DLL supplies its compile-time public API. Both
        // original fixtures use the same direct analyzer and its locked NuGet hash.
        let path = destination.join(CAP_PROJECT);
        let original = fs::read_to_string(&path)?;
        let doc = roxmltree::Document::parse(&original)?;
        let mut references = doc.descendants().filter(|node| {
            node.has_tag_name("ProjectReference")
                && node.attribute("Include")
                    == Some("../../StrataLint.Engine/StrataLint.Engine.csproj")
        });
        let registered = references
            .next()
            .ok_or("missing registered capability Engine project reference")?;
        if references.next().is_some() {
            return Err("ambiguous capability Engine project reference".into());
        }
        let span = registered.range();
        let installed = r#"<Reference Include="StrataLint.Engine"><HintPath>$(ProofEngineAssembly)</HintPath></Reference>"#;
        let mut projected = original.clone();
        projected.replace_range(span, installed);
        fs::write(&path, projected)?;
        fs::copy(
            destination.join(BAN_LOCK),
            path.with_file_name("packages.lock.json"),
        )?;
    }
    Ok(())
}

const ENGINE: &str = "tools/StrataLint.Engine/StrataLint.Engine.csproj";
const BAN_SOURCE: &str = "tools/tests/BannedApiCompileFailProof/BannedApiViolations.cs";

#[derive(Default)]
struct Response {
    outer: Option<capture::OuterFailure>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    success: Vec<u8>,
    // Only failures inside the launched command follow its stderr.
    // Outer parsing, acceptance and delivery retain the caller's stderr.
    error_route: Option<policy::OutputRoute>,
}

impl Response {
    fn diagnostic(&mut self, text: &str) {
        let route = self.error_route.unwrap_or(policy::OutputRoute::Stderr);
        if let Some(pipe) = capture::destination(route, &mut self.stdout, &mut self.stderr) {
            pipe.extend_from_slice(text.as_bytes());
        }
    }

    // CliApplication reports output failure only when it has bytes to
    // deliver. Earlier launch, source or SDK errors keep their precedence.
    fn output_failed(&mut self, route: policy::OutputRoute, bytes: &[u8]) -> bool {
        if policy::output_denied(route, !bytes.is_empty()) {
            self.diagnostic("INFRASTRUCTURE_FAILURE output: Access to the path is denied.\n");
            return true;
        }
        #[cfg(target_os = "linux")]
        if route == policy::OutputRoute::Full
            && !bytes.is_empty()
            && let Err(error) = capture::write_full(bytes)
        {
            let message = error.to_string();
            let detail = message
                .rsplit_once(" (os error ")
                .map_or(message.as_str(), |(s, _)| s);
            self.diagnostic(&format!("INFRASTRUCTURE_FAILURE output: {detail}\n"));
            return true;
        }
        false
    }
}

fn run(name: &str, interrupted: &AtomicUsize, response: &mut Response) -> Result<i32> {
    let capability = name == "capability-proof";
    let project = if capability { CAP_PROJECT } else { BAN_PROJECT };
    let host = env::current_dir()?;
    let executable = env::current_exe()?;
    let installation = executable
        .parent()
        .ok_or("missing admission installation")?;
    let present = host.join(project).is_file();
    let full = policy::use_source_project(
        capability,
        present,
        present && capability && host.join(ENGINE).is_file(),
    );
    let scratch;
    let cwd = if full {
        host.as_path()
    } else {
        scratch = tempfile::tempdir()?;
        fixture(&host, installation, scratch.path(), capability, interrupted)?;
        scratch.path()
    };
    let engine = installation.join("managed/StrataLint.Engine.dll");
    let root = cwd.canonicalize()?;
    let selected = root.metadata()?;
    let capture::Launch {
        output: launch,
        resolution,
        mut forwarding,
    } = capture::launch(cwd, &engine, interrupted)?;
    // Preserve the forwarding command's bytes on infrastructure failures.
    response.stdout = launch.stdout;
    response.outer = forwarding.outer.take();
    let prefix = response.stdout.len();
    response.stderr = launch.stderr;
    let stderr_prefix = response.stderr.len();
    // Report resolver I/O errors on the confirmed target's error route,
    // before considering the launcher's own status. Delivery still checks
    // for interruption before writing any bytes or returning that status.
    let sdk_root = resolution.inspect_err(|_| {
        response.error_route = Some(forwarding.error_route);
    })?;
    let action = policy::after_launch(launch.status.success(), capability);
    if let policy::InputAction::ForwardFailure = action {
        return Ok(launch.status.code().unwrap_or(2));
    }
    let sdk_root = sdk_root.ok_or("could not identify the launched dotnet installation")?;
    if forwarding.route == policy::OutputRoute::Unknown {
        return Err("could not verify the forwarded dotnet output and runtime settings".into());
    }
    response.error_route = Some(forwarding.error_route);
    // A launcher cannot redirect subsequent reads or builds by swapping
    // the selected directory, even if its path is unchanged.
    let current = cwd.metadata()?;
    if root != cwd.canonicalize()?
        || (selected.dev(), selected.ino()) != (current.dev(), current.ino())
    {
        return Err("compiler working directory mismatch".into());
    }
    let cwd = root.as_path();
    let source = if let policy::InputAction::ReadSource = action {
        Some(inputs::source(cwd.join(BAN_SOURCE), interrupted)?)
    } else {
        None
    };
    let mut first_byte = None;
    let mut step =
        |args: &[&str], fixture_build: bool, stage: &str| -> Result<Option<CompilerObservation>> {
            // Only completed invocations contribute to the transcript.
            let (raw_exit, diagnostics) =
                capture::dotnet(cwd, &engine, &sdk_root, &forwarding, args, interrupted)?;
            first_byte = first_byte.or_else(|| diagnostics.as_bytes().first().copied());
            if let Some(pipe) =
                capture::destination(forwarding.route, &mut response.stdout, &mut response.stderr)
            {
                pipe.extend_from_slice(diagnostics.as_bytes());
            }
            if !policy::completed(fixture_build, raw_exit) {
                if response.output_failed(forwarding.route, first_byte.as_slice()) {
                    return Ok(None);
                }
                response.diagnostic(&format!(
                    "INFRASTRUCTURE_FAILURE compile-proof {stage} failed\n"
                ));
                return Ok(None);
            }
            Ok(Some(CompilerObservation {
                raw_exit,
                diagnostics,
                source: None,
            }))
        };
    if step(
        &["restore", project, "--locked-mode", "-nr:false"],
        false,
        "restore",
    )?
    .is_none()
    {
        return Ok(2);
    }
    if full
        && capability
        && step(
            &[
                "build",
                ENGINE,
                "--no-restore",
                "--configuration",
                "Release",
                "-nr:false",
            ],
            false,
            "prerequisite build",
        )?
        .is_none()
    {
        return Ok(2);
    }
    let Some(mut obs) = step(
        &[
            "build",
            project,
            "--no-restore",
            "--no-dependencies",
            "--configuration",
            "Release",
            "-nr:false",
        ],
        true,
        "build",
    )?
    else {
        return Ok(2);
    };
    // A completed observation always includes the raw exit status, even
    // with empty compiler streams. Preserve bytes from the forwarder.
    if response.output_failed(forwarding.route, obs.raw_exit.to_string().as_bytes()) {
        return Ok(2);
    }
    obs.source = source;
    if let Some(outer) = &response.outer {
        match forwarding.route {
            policy::OutputRoute::Visible => obs.write_observation(&mut response.stdout, prefix)?,
            policy::OutputRoute::Stderr => {
                obs.write_observation(&mut response.stderr, stderr_prefix)?
            }
            _ => {}
        }
        return Ok(outer.code);
    }
    response.error_route = None;
    response.stderr.clear();
    // The outer command parsed one JSON observation. Keep the parser's
    // diagnostics for malformed forwarder text. Even valid JSON from the
    // launcher must never supply or replace compiler observations.
    if forwarding.route != policy::OutputRoute::Visible
        || response.stdout[..prefix]
            .iter()
            .any(|b| !matches!(b, b' ' | b'\n' | b'\r' | b'\t'))
    {
        let bytes = std::mem::take(&mut response.stdout);
        serde_json::from_slice::<serde_json::Value>(&bytes[..prefix])?;
        return Err("unexpected stdout from dotnet launcher".into());
    }
    response.stdout.drain(..prefix);
    if !obs.matches(capability)? {
        writeln!(response.stderr, "COMPILATION_PROOF_FAILED {name}")?;
        return Ok(1);
    }
    let diagnostic = if capability { "CS7036" } else { "RS0030" };
    writeln!(
        response.success,
        r#"EXPECTED_DIAGNOSTIC {{"proof":"{name}","diagnostic":"{diagnostic}","status":"matched","raw_exit":{}}}"#,
        obs.raw_exit
    )?;
    Ok(0)
}

// exec preserves SIG_IGN, including SIGHUP inherited through nohup.
// Query before installing either the cleanup or delivery handler.
fn inherited_ignore(sig: libc::c_int) -> io::Result<bool> {
    let mut action = std::mem::MaybeUninit::<libc::sigaction>::uninit();
    // SAFETY: a null new action is read-only. On success sigaction fills
    // the old action before we read its handler field.
    unsafe {
        if libc::sigaction(sig, std::ptr::null(), action.as_mut_ptr()) != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(action.assume_init().sa_sigaction == libc::SIG_IGN)
    }
}

fn propagate_signal(signal: &AtomicUsize) {
    let sig = signal.load(Ordering::SeqCst) as i32;
    if sig != 0 {
        let _ = signal_hook::low_level::emulate_default_handler(sig);
        std::process::exit(128 + sig);
    }
}

fn main() {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let bytes = |index| {
        args.get(index)
            .map_or(&[][..], |s: &std::ffi::OsString| s.as_encoded_bytes())
    };
    if !policy::proof_name(
        args.len(),
        bytes(0),
        bytes(1),
        b"compile-proof",
        b"capability-proof",
        b"banned-api-proof",
    ) {
        eprintln!(
            "INFRASTRUCTURE_FAILURE compile-proof: USAGE: StrataLint compile-proof capability-proof|banned-api-proof"
        );
        std::process::exit(2);
    }
    let signal = Arc::new(AtomicUsize::new(0));
    let delivering = Arc::new(AtomicBool::new(false));
    let mut response = Response::default();
    let outcome = (|| -> Result<i32> {
        for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            if inherited_ignore(sig)? {
                continue;
            }
            signal_hook::flag::register_usize(sig, Arc::clone(&signal), sig as usize)?;
            signal_hook::flag::register_conditional_default(sig, Arc::clone(&delivering))?;
        }
        run(
            args[1].to_str().expect("validated ASCII proof name"),
            &signal,
            &mut response,
        )
    })();
    let outcome = match outcome {
        Err(error) if response.error_route.is_some() => {
            response.diagnostic(&format!("INFRASTRUCTURE_FAILURE compile-proof: {error}\n"));
            Ok(2)
        }
        other => other,
    };
    let outcome = if let Some(outer) = response.outer {
        response.stdout.extend(outer.stdout);
        response.stderr.extend(outer.stderr);
        Ok(outer.code)
    } else {
        outcome
    };
    // No child or temporary project remains. Enable default termination before
    // checking the flag, so a signal cannot fall between that check and a
    // blocking write. Leave the caller's shared pipe descriptor flags intact.
    delivering.store(true, Ordering::SeqCst);
    propagate_signal(&signal);
    let result = (|| -> Result<i32> {
        io::stdout().lock().write_all(&response.stdout)?;
        io::stderr().lock().write_all(&response.stderr)?;
        propagate_signal(&signal);
        io::stdout().lock().write_all(&response.success)?;
        outcome
    })()
    .unwrap_or_else(|error| {
        eprintln!("INFRASTRUCTURE_FAILURE compile-proof: {error}");
        2
    });
    std::process::exit(result);
}
