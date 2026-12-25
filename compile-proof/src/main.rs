mod capture;
use std::{
    io::Write,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use trureturing_admission as policy;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

use policy::{compilation_proof_matches, proof_rows_match};
use regex::Regex;
use std::{collections::BTreeSet, env, fs, path::Path, sync::LazyLock};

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

fn fixture(root: &Path, installation: &Path, destination: &Path, capability: bool) -> Result<()> {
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
    for logical in files {
        let local = root.join(logical);
        let source = if local.try_exists()? {
            local
        } else {
            published.join(logical)
        };
        let target = destination.join(logical);
        fs::create_dir_all(target.parent().unwrap())?;
        fs::copy(source, &target)?;
    }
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

// Match File.ReadAllText's BOM detection before mapping markers to compiler rows.
fn source_text(path: &Path) -> Result<String> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!("Could not find file '{}'.", path.display()).into());
        }
        Err(err)
            if err.kind() == std::io::ErrorKind::PermissionDenied
                || err.kind() == std::io::ErrorKind::IsADirectory =>
        {
            return Err(format!("Access to the path '{}' is denied.", path.display()).into());
        }
        Err(err) => return Err(err.into()),
    };
    Ok(match bytes.as_slice() {
        [255, 254, 0, 0, rest @ ..] | [0, 0, 254, 255, rest @ ..] => {
            let decode = if bytes[0] == 255 {
                u32::from_le_bytes
            } else {
                u32::from_be_bytes
            };
            rest.as_chunks::<4>()
                .0
                .iter()
                .map(|b| char::from_u32(decode(*b)).unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect()
        }
        [255, 254, rest @ ..] | [254, 255, rest @ ..] => {
            let decode = if bytes[0] == 255 {
                u16::from_le_bytes
            } else {
                u16::from_be_bytes
            };
            char::decode_utf16(rest.as_chunks::<2>().0.iter().copied().map(decode))
                .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect()
        }
        data => {
            String::from_utf8_lossy(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data)).into_owned()
        }
    })
}

fn run(name: &str, interrupted: &AtomicUsize) -> Result<i32> {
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
        fixture(&host, installation, scratch.path(), capability)?;
        scratch.path()
    };
    let source = if capability {
        None
    } else {
        match source_text(&cwd.join(BAN_SOURCE)) {
            Ok(text) => Some(text),
            Err(error) if full => return Err(capture::lookup_error().map_or(error, Into::into)),
            Err(error) => return Err(error),
        }
    };
    let engine = installation.join("managed/StrataLint.Engine.dll");
    let mut transcript = String::new();
    let mut step =
        |args: &[&str], fixture_build: bool, stage: &str| -> Result<Option<CompilerObservation>> {
            // Capture is atomic per SDK invocation. Earlier stages have already
            // completed even if the next pipe overflows, times out or fails to start.
            let (raw_exit, diagnostics) = match capture::dotnet(cwd, &engine, args, interrupted) {
                Ok(result) => result,
                Err(error) => {
                    if interrupted.load(Ordering::SeqCst) == 0 {
                        std::io::stdout().lock().write_all(transcript.as_bytes())?;
                    }
                    return Err(error);
                }
            };
            transcript.push_str(&diagnostics);
            if !policy::completed(fixture_build, raw_exit) {
                std::io::stdout().lock().write_all(transcript.as_bytes())?;
                eprintln!("INFRASTRUCTURE_FAILURE compile-proof {stage} failed");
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
    std::io::stdout().lock().write_all(transcript.as_bytes())?;
    if !obs.matches(capability)? {
        eprintln!("COMPILATION_PROOF_FAILED {name}");
        return Ok(1);
    }
    let diagnostic = if capability { "CS7036" } else { "RS0030" };
    println!(
        r#"EXPECTED_DIAGNOSTIC {{"proof":"{name}","diagnostic":"{diagnostic}","status":"matched","raw_exit":{}}}"#,
        obs.raw_exit
    );
    Ok(0)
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
    let outcome = (|| -> Result<i32> {
        for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            signal_hook::flag::register_usize(sig, Arc::clone(&signal), sig as usize)?;
        }
        run(name.unwrap(), &signal)
    })();
    let sig = signal.load(Ordering::SeqCst) as i32;
    if sig != 0 {
        let _ = signal_hook::low_level::emulate_default_handler(sig);
        std::process::exit(128 + sig);
    }
    let result = outcome.unwrap_or_else(|error| {
        eprintln!("INFRASTRUCTURE_FAILURE compile-proof: {error}");
        2
    });
    std::process::exit(result);
}
