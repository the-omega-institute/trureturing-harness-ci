mod capture;
use std::{
    io::{self, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};
use trureturing_admission as policy;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

use policy::{compilation_proof_matches, proof_rows_match};
use regex::Regex;
use std::{
    collections::BTreeSet,
    env, fs,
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
        loop {
            if interrupted.load(Ordering::SeqCst) != 0 {
                // The CLI exits by signal after dropping its scratch directory.
                // Joining a worker blocked in open would prevent termination.
                return Err(io::Error::from(io::ErrorKind::Interrupted).into());
            }
            match results.recv_timeout(Duration::from_millis(25)) {
                Ok(result) => {
                    result?;
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(error) => return Err(error.into()),
            }
        }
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
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    success: Vec<u8>,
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
    let inputs = capture::inputs(
        cwd,
        &engine,
        (!capability).then_some(BAN_SOURCE),
        interrupted,
    )?;
    if !inputs.status.success() {
        response.stdout = inputs.stdout;
        response.stderr = inputs.stderr;
        return Ok(inputs.status.code().unwrap_or(2));
    }
    let observed = String::from_utf8(inputs.stdout)?;
    let (root, text) = observed
        .split_once('\0')
        .ok_or("missing compiler working directory")?;
    // The reader may report the physical path of a linked temporary directory.
    // It must never redirect SDK commands to another project.
    let root = Path::new(root);
    if !root.is_absolute() || root != cwd.canonicalize()? {
        return Err("compiler working directory mismatch".into());
    }
    let cwd = root;
    let source = (!capability).then(|| text.to_owned());
    let mut step =
        |args: &[&str], fixture_build: bool, stage: &str| -> Result<Option<CompilerObservation>> {
            // Only completed invocations contribute to the transcript.
            let (raw_exit, diagnostics) = capture::dotnet(cwd, &engine, args, interrupted)?;
            response.stdout.extend_from_slice(diagnostics.as_bytes());
            if !policy::completed(fixture_build, raw_exit) {
                writeln!(
                    response.stderr,
                    "INFRASTRUCTURE_FAILURE compile-proof {stage} failed"
                )?;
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
    obs.source = source;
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
    let name = args.get(1).and_then(|n| n.to_str());
    if args.len() != 2
        || args[0] != "compile-proof"
        || !matches!(name, Some("capability-proof" | "banned-api-proof"))
    {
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
        run(name.unwrap(), &signal, &mut response)
    })();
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
